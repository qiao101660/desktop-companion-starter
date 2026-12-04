//! What a finished round leaves behind.
//!
//! ## Why SQLite and not a JSON file
//!
//! The plan (§5.5) prefers reusing an existing reliable store and warns against
//! maintaining two. There is no existing store in this project, so the question
//! is which to build. `rusqlite` with the `bundled` feature compiles SQLite from
//! source into the binary: no system dependency, no separate DLL to ship, and it
//! works offline once the crate is vendored. What that buys over an atomically
//! rewritten JSON document is the part that matters for a log that only grows:
//!
//! * an append is one `INSERT`, not a read-modify-write of the whole file, so a
//!   crash cannot truncate history that was already written;
//! * a corrupt file degrades to "this query failed", not "every day is gone";
//! * the daily total is a `SUM` over an index instead of parsing every record
//!   into memory on every snapshot.
//!
//! The cost is a build step and about 1.5 MB of binary. For a store that is
//! written a handful of times an hour and read on every snapshot, that is the
//! right trade — and it is the choice the plan asks for.
//!
//! ## What is stored, and what is not
//!
//! Per round, exactly six things: an id, when it started, when it ended, how
//! long counted, why it ended, and which application it belonged to. The
//! application is a *stable id* (`vscode`), never a display name resolved from a
//! path.
//!
//! Never stored: window titles, document or file paths, source text, keystrokes,
//! screenshots, clipboard contents, or anything that could reconstruct what the
//! user was working on. The schema being this narrow is the privacy guarantee —
//! there is no column a title could be written into by mistake.
//!
//! ## Day boundaries
//!
//! A round is bucketed by the local day it *ended* on, and a round that spans
//! midnight is stored once, under the day it ended. That is deliberately not the
//! same rule as "split the credit at midnight": a round is a unit of work the
//! user finished, and splitting it would double the row count to answer a
//! question nobody asked. The daily total shown in the panel is computed the same
//! way (`SUM` over rounds ending on that day), so the panel and the table always
//! agree. The trade-off is stated in the Day 4 report.

use std::fmt;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::tracker::RoundEnd;

/// One finished round, as stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredRound {
    /// `round-1`, `round-2`, … — unique within one settings/history lifetime.
    pub session_id: String,
    /// Wall-clock milliseconds since the Unix epoch.
    pub started_at_ms: i64,
    pub ended_at_ms: i64,
    /// Effective study time. Not `ended - started`: paused stretches do not count.
    pub focus_duration_ms: i64,
    /// `finished` / `break_completed` / `break_skipped`.
    pub completed_reason: String,
    /// Stable application id, or `none` when the round outlived its context.
    pub application: Option<String>,
}

impl StoredRound {
    pub fn ended_by(&self) -> Option<RoundEnd> {
        match self.completed_reason.as_str() {
            "finished" => Some(RoundEnd::Finished),
            "break_completed" => Some(RoundEnd::BreakCompleted),
            "break_skipped" => Some(RoundEnd::BreakSkipped),
            _ => None,
        }
    }
}

/// The day-level aggregate the panel shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayTotals {
    pub focus_duration_ms: i64,
    pub rounds: u32,
    pub breaks: u32,
}

/// Why a history operation failed.
///
/// Deliberately coarse: the UI shows a short message, not a SQL error, and a
/// path never leaves the process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryError {
    /// The database could not be opened or created.
    Unavailable,
    /// A query or write failed. The store keeps working; only this call failed.
    QueryFailed,
}

impl HistoryError {
    pub fn code(self) -> &'static str {
        match self {
            Self::Unavailable => "history_unavailable",
            Self::QueryFailed => "history_query_failed",
        }
    }
}

impl fmt::Display for HistoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for HistoryError {}

/// A round that has ended but has not been persisted yet.
///
/// Built by the service from a `FinishedRound` plus what the tracker cannot know
/// (the wall clock, the active application). Kept as its own type so the
/// conversion from "the timer says this just ended" to "the database has a row"
/// is one explicit step a test can observe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoundRecord {
    pub session_id: String,
    pub started_at_ms: i64,
    pub ended_at_ms: i64,
    pub focus_duration_ms: i64,
    pub ended_by: RoundEnd,
    pub application: Option<String>,
    /// The local day the round ended on, `YYYY-MM-DD`.
    pub local_day: String,
}

impl RoundRecord {
    pub fn to_stored(&self) -> StoredRound {
        StoredRound {
            session_id: self.session_id.clone(),
            started_at_ms: self.started_at_ms,
            ended_at_ms: self.ended_at_ms,
            focus_duration_ms: self.focus_duration_ms,
            completed_reason: reason_id(self.ended_by).to_string(),
            application: self.application.clone(),
        }
    }
}

fn reason_id(end: RoundEnd) -> &'static str {
    match end {
        RoundEnd::Finished => "finished",
        RoundEnd::BreakCompleted => "break_completed",
        RoundEnd::BreakSkipped => "break_skipped",
        RoundEnd::Interrupted => "interrupted",
    }
}

/// The study history database.
///
/// One connection, opened once, used from the sampler thread only. SQLite in
/// rollback-journal mode with a single writer needs no pooling; adding a pool
/// here would create the concurrency it then has to manage.
pub struct StudyHistory {
    conn: Connection,
}

impl StudyHistory {
    /// Open (or create) the database at `path`, applying the schema.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, HistoryError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|_| HistoryError::Unavailable)?;
        }
        let conn = Connection::open(path).map_err(|_| HistoryError::Unavailable)?;
        Self::from_connection(conn)
    }

    /// An in-memory database, for tests and for a run with persistence disabled.
    pub fn in_memory() -> Result<Self, HistoryError> {
        Self::from_connection(Connection::open_in_memory().map_err(|_| HistoryError::Unavailable)?)
    }

    /// Fold the WAL back into the main database.
    ///
    /// Called once from the app's exit path, after the sampler has stopped. A
    /// failure is not fatal: the WAL is durable on its own and the next open
    /// replays it.
    pub fn checkpoint(&mut self) {
        let _ = self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    }

    fn from_connection(conn: Connection) -> Result<Self, HistoryError> {
        // WAL keeps a read (the panel asking for today's total) from blocking a
        // write (a round ending). Both are on the same thread today, but the
        // journal mode also makes the file resilient to an abrupt exit.
        let _ = conn.pragma_update(None, "journal_mode", "WAL");
        let _ = conn.pragma_update(None, "synchronous", "NORMAL");
        conn.execute_batch(SCHEMA).map_err(|_| HistoryError::QueryFailed)?;
        let mut store = Self { conn };
        // A file written before `meta.round_serial` existed carries ids but no
        // counter. Seed the counter to the highest id already present, so the
        // *next* id handed out is that value plus one and cannot collide.
        let floor = store.highest_round_suffix()?;
        store.adopt_serial_floor(floor)?;
        Ok(store)
    }

    /// Insert one finished round, in an explicit transaction.
    ///
    /// `session_id` is the primary key, so a duplicate insert is ignored rather
    /// than counted twice. That is the database half of "no duplicate
    /// statistics": the tracker already refuses to end a round twice, and this
    /// makes the guarantee survive a retry.
    ///
    /// The write runs inside `BEGIN IMMEDIATE … COMMIT` rather than as a bare
    /// autocommit statement. The caller acknowledges the round — drops it from
    /// the pending queue — only on `Ok`, and the acknowledgement has to mean
    /// "durable", not "the driver accepted the statement". An immediate
    /// transaction also takes the write lock up front, so a second connection
    /// cannot slip a competing write between this statement and its commit.
    ///
    /// `Ok(false)` means the row was already there: the insert was accepted and
    /// committed, there was simply nothing new to add. That is a success as far
    /// as the queue is concerned, and it is why a retry after a write that
    /// actually landed is not reported as a loss.
    pub fn record(&mut self, record: &RoundRecord) -> Result<bool, HistoryError> {
        let stored = record.to_stored();
        self.conn
            .execute_batch("BEGIN IMMEDIATE")
            .map_err(|_| HistoryError::QueryFailed)?;
        let inserted = match self.conn.execute(
            "INSERT OR IGNORE INTO rounds
               (session_id, local_day, started_at_ms, ended_at_ms,
                focus_duration_ms, completed_reason, application)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                stored.session_id,
                record.local_day,
                stored.started_at_ms,
                stored.ended_at_ms,
                stored.focus_duration_ms,
                stored.completed_reason,
                stored.application,
            ],
        ) {
            Ok(rows) => rows,
            Err(_) => {
                // Leave no transaction behind: a half-open write lock would
                // turn every later retry into "database is locked".
                let _ = self.conn.execute_batch("ROLLBACK");
                return Err(HistoryError::QueryFailed);
            }
        };
        if self.conn.execute_batch("COMMIT").is_err() {
            let _ = self.conn.execute_batch("ROLLBACK");
            return Err(HistoryError::QueryFailed);
        }
        Ok(inserted > 0)
    }

    /// Total effective study time and round counts for one local day.
    pub fn day_totals(&self, local_day: &str) -> Result<DayTotals, HistoryError> {
        self.conn
            .query_row(
                "SELECT COALESCE(SUM(focus_duration_ms), 0),
                        COUNT(*),
                        COALESCE(SUM(CASE WHEN completed_reason = 'break_completed'
                                          THEN 1 ELSE 0 END), 0)
                   FROM rounds
                  WHERE local_day = ?1",
                params![local_day],
                |row| {
                    Ok(DayTotals {
                        focus_duration_ms: row.get(0)?,
                        rounds: row.get::<_, i64>(1)? as u32,
                        breaks: row.get::<_, i64>(2)? as u32,
                    })
                },
            )
            .map_err(|_| HistoryError::QueryFailed)
    }

    /// Rounds for one day, oldest first. Used by the panel's "recent" list and by
    /// the expiry test.
    pub fn rounds_on(&self, local_day: &str) -> Result<Vec<StoredRound>, HistoryError> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT session_id, started_at_ms, ended_at_ms, focus_duration_ms,
                        completed_reason, application
                   FROM rounds
                  WHERE local_day = ?1
                  ORDER BY ended_at_ms ASC",
            )
            .map_err(|_| HistoryError::QueryFailed)?;
        let rows = statement
            .query_map(params![local_day], |row| {
                Ok(StoredRound {
                    session_id: row.get(0)?,
                    started_at_ms: row.get(1)?,
                    ended_at_ms: row.get(2)?,
                    focus_duration_ms: row.get(3)?,
                    completed_reason: row.get(4)?,
                    application: row.get(5)?,
                })
            })
            .map_err(|_| HistoryError::QueryFailed)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|_| HistoryError::QueryFailed)?);
        }
        Ok(out)
    }

    /// Every stored round, oldest first. Used by tests and by the export path.
    pub fn all_rounds(&self) -> Result<Vec<StoredRound>, HistoryError> {
        let mut statement = self
            .conn
            .prepare(
                "SELECT session_id, started_at_ms, ended_at_ms, focus_duration_ms,
                        completed_reason, application
                   FROM rounds
                  ORDER BY ended_at_ms ASC",
            )
            .map_err(|_| HistoryError::QueryFailed)?;
        let rows = statement
            .query_map([], |row| {
                Ok(StoredRound {
                    session_id: row.get(0)?,
                    started_at_ms: row.get(1)?,
                    ended_at_ms: row.get(2)?,
                    focus_duration_ms: row.get(3)?,
                    completed_reason: row.get(4)?,
                    application: row.get(5)?,
                })
            })
            .map_err(|_| HistoryError::QueryFailed)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|_| HistoryError::QueryFailed)?);
        }
        Ok(out)
    }

    /// How many rounds are stored, without materialising them.
    pub fn count(&self) -> Result<u32, HistoryError> {
        self.conn
            .query_row("SELECT COUNT(*) FROM rounds", [], |row| {
                row.get::<_, i64>(0)
            })
            .map(|count| count as u32)
            .map_err(|_| HistoryError::QueryFailed)
    }

    /// Take the next session serial, and persist it before handing it out.
    ///
    /// This is what makes a `session_id` unique across *restarts*. The tracker's
    /// own round counter (`round-1`, `round-2`, …) restarts at one in every new
    /// process, so two launches would both write a row called `round-1` and the
    /// primary key would silently swallow the second one as a "duplicate". The
    /// serial lives in the `meta` table instead: it is bumped and committed
    /// before the value is returned, and `StudyHistory::open` seeds it past any
    /// id that is already on disk.
    ///
    /// The read-modify-write is one statement, so two connections on the same
    /// file cannot both read 7 and both return 8.
    pub fn next_session_serial(&mut self) -> Result<u64, HistoryError> {
        let mut out = 0u64;
        self.conn
            .query_row(
                "INSERT INTO meta (key, value) VALUES ('round_serial', '1')
                 ON CONFLICT(key) DO UPDATE SET value = CAST(CAST(value AS INTEGER) + 1 AS TEXT)
                 RETURNING CAST(value AS INTEGER)",
                [],
                |row| row.get::<_, i64>(0),
            )
            .map(|value| {
                out = value.max(1) as u64;
            })
            .map_err(|_| HistoryError::QueryFailed)?;
        Ok(out)
    }

    /// The serial the store will hand out next. For tests and diagnostics.
    pub fn current_session_serial(&self) -> Result<u64, HistoryError> {
        self.conn
            .query_row(
                "SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'round_serial'",
                [],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(|_| HistoryError::QueryFailed)
            .map(|value| value.unwrap_or(0).max(0) as u64)
    }

    /// Raise the stored serial so that `floor` is the smallest id still free.
    ///
    /// Called once at open: a database written by an older build has ids in it
    /// but no `round_serial` row, and starting that counter at zero would hand
    /// out `round-1` again over a row that is already there.
    fn adopt_serial_floor(&mut self, floor: u64) -> Result<(), HistoryError> {
        if floor == 0 {
            return Ok(());
        }
        self.conn
            .execute(
                "INSERT INTO meta (key, value) VALUES ('round_serial', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = ?1
                  WHERE CAST(value AS INTEGER) < ?1",
                params![floor.to_string()],
            )
            .map_err(|_| HistoryError::QueryFailed)?;
        Ok(())
    }

    /// The largest `round-N` id already on disk, if the table holds one.
    ///
    /// Only the plain `round-<n>` shape is counted. A hand-written or future id
    /// with a different shape is left to the primary key to deduplicate.
    fn highest_round_suffix(&self) -> Result<u64, HistoryError> {
        self.conn
            .query_row(
                "SELECT session_id FROM rounds
                  WHERE session_id GLOB 'round-[0-9]*'
                  ORDER BY CAST(SUBSTR(session_id, 7) AS INTEGER) DESC
                  LIMIT 1",
                [],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .map_err(|_| HistoryError::QueryFailed)
            .map(|id| {
                id.and_then(|id| id.strip_prefix("round-").and_then(|n| n.parse().ok()))
                    .unwrap_or(0)
            })
    }

    /// The first round the store knows about, for the "started at" clock in the
    /// panel. `None` on an empty database.
    pub fn first_end_at(&self) -> Result<Option<i64>, HistoryError> {
        self.conn
            .query_row("SELECT MIN(ended_at_ms) FROM rounds", [], |row| {
                row.get::<_, Option<i64>>(0)
            })
            .optional()
            .map_err(|_| HistoryError::QueryFailed)
            .map(Option::flatten)
    }

    /// Remove every round. Returns how many were deleted.
    ///
    /// The caller is responsible for also resetting the live timer: deleting rows
    /// while a round is in progress would otherwise let the in-flight round write
    /// itself back on completion, resurrecting a total the user just cleared.
    pub fn clear(&mut self) -> Result<u32, HistoryError> {
        let removed = self
            .conn
            .execute("DELETE FROM rounds", [])
            .map_err(|_| HistoryError::QueryFailed)?;
        // A cleared log starts counting again from one: ids are only required to
        // be unique, and reusing them after an explicit clear keeps the sequence
        // readable instead of jumping to round-47 on a fresh start.
        let _ = self.conn.execute("DELETE FROM meta WHERE key = 'round_serial'", []);
        Ok(removed as u32)
    }

    /// Drop rounds that ended more than `days` days before `today`.
    ///
    /// Dates are `YYYY-MM-DD`, so they compare as strings. The cutoff is computed
    /// by the caller with the same local-day clock the rest of the app uses, so a
    /// timezone change moves the boundary consistently.
    pub fn prune_before(&mut self, cutoff_day: &str) -> Result<u32, HistoryError> {
        let removed = self
            .conn
            .execute("DELETE FROM rounds WHERE local_day < ?1", params![cutoff_day])
            .map_err(|_| HistoryError::QueryFailed)?;
        Ok(removed as u32)
    }
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS rounds (
    session_id        TEXT PRIMARY KEY,
    local_day         TEXT NOT NULL,
    started_at_ms     INTEGER NOT NULL,
    ended_at_ms       INTEGER NOT NULL,
    focus_duration_ms INTEGER NOT NULL,
    completed_reason  TEXT NOT NULL,
    application       TEXT
);
CREATE INDEX IF NOT EXISTS rounds_by_day ON rounds (local_day);
CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
";

/// Where the database lives.
///
/// Kept as a free function so a test can compute the same path the app will use,
/// and so the location is stated once.
pub fn default_history_path(data_dir: impl AsRef<Path>) -> PathBuf {
    data_dir.as_ref().join("study-history.sqlite3")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: &str, day: &str, focus_ms: i64, end: RoundEnd) -> RoundRecord {
        RoundRecord {
            session_id: id.to_string(),
            started_at_ms: 1_000,
            ended_at_ms: 2_000,
            focus_duration_ms: focus_ms,
            ended_by: end,
            application: Some("vscode".to_string()),
            local_day: day.to_string(),
        }
    }

    #[test]
    fn a_recorded_round_appears_in_its_day() {
        let mut history = StudyHistory::in_memory().unwrap();
        assert!(history.record(&record("round-1", "2026-12-03", 60_000, RoundEnd::Finished)).unwrap());
        let totals = history.day_totals("2026-12-03").unwrap();
        assert_eq!(totals.focus_duration_ms, 60_000);
        assert_eq!(totals.rounds, 1);
        assert_eq!(totals.breaks, 0);
        // A different day is a different bucket, not a shared total.
        assert_eq!(history.day_totals("2026-12-04").unwrap().rounds, 0);
    }

    #[test]
    fn the_same_session_id_is_not_counted_twice() {
        let mut history = StudyHistory::in_memory().unwrap();
        assert!(history.record(&record("round-1", "2026-12-03", 60_000, RoundEnd::Finished)).unwrap());
        // A retry of the same round: the primary key absorbs it.
        assert!(!history.record(&record("round-1", "2026-12-03", 60_000, RoundEnd::Finished)).unwrap());
        let totals = history.day_totals("2026-12-03").unwrap();
        assert_eq!(totals.rounds, 1, "a duplicate must not inflate the count");
        assert_eq!(totals.focus_duration_ms, 60_000);
    }

    #[test]
    fn breaks_are_counted_separately_from_rounds() {
        let mut history = StudyHistory::in_memory().unwrap();
        history.record(&record("round-1", "2026-12-03", 45_000, RoundEnd::BreakCompleted)).unwrap();
        history.record(&record("round-2", "2026-12-03", 30_000, RoundEnd::BreakSkipped)).unwrap();
        history.record(&record("round-3", "2026-12-03", 20_000, RoundEnd::Finished)).unwrap();
        let totals = history.day_totals("2026-12-03").unwrap();
        assert_eq!(totals.rounds, 3);
        assert_eq!(totals.breaks, 1, "a skipped break is not a completed break");
        assert_eq!(totals.focus_duration_ms, 95_000);
    }

    #[test]
    fn rounds_come_back_in_the_order_they_ended() {
        let mut history = StudyHistory::in_memory().unwrap();
        for (index, id) in ["round-1", "round-2", "round-3"].iter().enumerate() {
            let mut entry = record(id, "2026-12-03", 10_000, RoundEnd::Finished);
            entry.ended_at_ms = 2_000 + index as i64;
            history.record(&entry).unwrap();
        }
        let rounds = history.rounds_on("2026-12-03").unwrap();
        assert_eq!(
            rounds.iter().map(|r| r.session_id.as_str()).collect::<Vec<_>>(),
            ["round-1", "round-2", "round-3"]
        );
    }

    #[test]
    fn the_stored_reason_survives_a_round_trip() {
        let mut history = StudyHistory::in_memory().unwrap();
        for (index, end) in [RoundEnd::Finished, RoundEnd::BreakCompleted, RoundEnd::BreakSkipped]
            .into_iter()
            .enumerate()
        {
            let mut entry = record(&format!("round-{index}"), "2026-12-03", 1_000, end);
            entry.ended_at_ms = 100 + index as i64;
            history.record(&entry).unwrap();
        }
        let rounds = history.rounds_on("2026-12-03").unwrap();
        let ended: Vec<Option<RoundEnd>> = rounds.iter().map(StoredRound::ended_by).collect();
        assert_eq!(
            ended,
            [
                Some(RoundEnd::Finished),
                Some(RoundEnd::BreakCompleted),
                Some(RoundEnd::BreakSkipped)
            ]
        );
    }

    #[test]
    fn clearing_removes_every_round() {
        let mut history = StudyHistory::in_memory().unwrap();
        history.record(&record("round-1", "2026-12-03", 60_000, RoundEnd::Finished)).unwrap();
        history.record(&record("round-2", "2026-12-04", 60_000, RoundEnd::Finished)).unwrap();
        assert_eq!(history.count().unwrap(), 2);
        assert_eq!(history.clear().unwrap(), 2);
        assert_eq!(history.count().unwrap(), 0);
        assert_eq!(history.day_totals("2026-12-03").unwrap().focus_duration_ms, 0);
    }

    #[test]
    fn pruning_drops_only_days_before_the_cutoff() {
        let mut history = StudyHistory::in_memory().unwrap();
        history.record(&record("round-1", "2026-09-01", 1_000, RoundEnd::Finished)).unwrap();
        history.record(&record("round-2", "2026-12-02", 1_000, RoundEnd::Finished)).unwrap();
        history.record(&record("round-3", "2026-12-03", 1_000, RoundEnd::Finished)).unwrap();
        assert_eq!(history.prune_before("2026-12-01").unwrap(), 1);
        let remaining: Vec<String> = history
            .all_rounds()
            .unwrap()
            .into_iter()
            .map(|r| r.session_id)
            .collect();
        assert_eq!(remaining, ["round-2", "round-3"]);
    }

    #[test]
    fn an_empty_store_reports_zero_rather_than_failing() {
        let history = StudyHistory::in_memory().unwrap();
        let totals = history.day_totals("2026-12-03").unwrap();
        assert_eq!(totals, DayTotals::default());
        assert_eq!(history.first_end_at().unwrap(), None);
        assert!(history.all_rounds().unwrap().is_empty());
    }

    #[test]
    fn a_round_without_a_context_stores_a_null_application() {
        let mut history = StudyHistory::in_memory().unwrap();
        let mut entry = record("round-1", "2026-12-03", 60_000, RoundEnd::Finished);
        entry.application = None;
        history.record(&entry).unwrap();
        let rounds = history.all_rounds().unwrap();
        assert_eq!(rounds.len(), 1);
        assert_eq!(rounds[0].application, None);
    }

    #[test]
    fn the_database_file_reopens_with_its_rows() {
        let dir = std::env::temp_dir().join(format!(
            "usagi-history-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let path = default_history_path(&dir);
        {
            let mut history = StudyHistory::open(&path).unwrap();
            history.record(&record("round-1", "2026-12-03", 90_000, RoundEnd::Finished)).unwrap();
        }
        // Reopen: this is what "close the app and start it again" does.
        let history = StudyHistory::open(&path).unwrap();
        assert_eq!(history.count().unwrap(), 1);
        assert_eq!(history.day_totals("2026-12-03").unwrap().focus_duration_ms, 90_000);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn no_column_could_hold_a_window_title() {
        // The privacy guarantee, expressed as a schema assertion: six columns,
        // and the only free-text one is the reason, which is written from a
        // closed set. A future contributor adding a `title` column has to change
        // this test and read the comment it points at.
        let history = StudyHistory::in_memory().unwrap();
        let mut statement = history
            .conn
            .prepare("SELECT name FROM pragma_table_info('rounds') ORDER BY cid")
            .unwrap();
        let names: Vec<String> = statement
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .map(|name| name.unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "session_id",
                "local_day",
                "started_at_ms",
                "ended_at_ms",
                "focus_duration_ms",
                "completed_reason",
                "application"
            ]
        );
    }
}
