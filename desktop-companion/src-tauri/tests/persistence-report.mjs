import { execFile } from "node:child_process";
import { mkdir, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";

const run = promisify(execFile);

// The persistence suite is a Rust integration test, so its result is an
// `unstable` libtest JSON stream. That stream is the source of truth here: the
// report is a transcription of it plus the review mapping, never a re-statement
// of what the tests are supposed to assert.
//
// Both paths are derived from this file rather than from `process.cwd()`, so
// `node tests/persistence-report.mjs` and `node persistence-report.mjs` produce
// the same report — running it from the wrong directory used to yield an
// all-MISSING report that looked like a failure.
const crateDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(crateDir, "..");
const artifacts = path.join(repoRoot, "tests", "artifacts", "v04-1");
await mkdir(artifacts, { recursive: true });

const cwd = crateDir;
let raw = "";
let exitCode = 0;
try {
  const out = await run(
    "cargo",
    ["test", "--test", "persistence_regression", "--", "--format", "json", "-Z", "unstable-options"],
    { cwd, maxBuffer: 32 * 1024 * 1024, env: { ...process.env, RUSTC_BOOTSTRAP: "1" } }
  );
  raw = out.stdout;
} catch (error) {
  raw = `${error.stdout ?? ""}${error.stderr ?? ""}`;
  exitCode = error.code ?? 1;
}

// `--format json` needs a nightly flag; on stable the run above falls back to
// the human format. Parse whichever arrived, so the report is never empty just
// because the toolchain changed.
const fromJson = [];
for (const line of raw.split(/\r?\n/)) {
  if (!line.startsWith("{")) continue;
  let event;
  try {
    event = JSON.parse(line);
  } catch {
    continue;
  }
  if (event.type === "test" && event.event === "ok") {
    fromJson.push({
      name: event.name,
      status: event.event,
      ...(typeof event.exec_time === "number" ? { execTimeSec: event.exec_time } : {})
    });
  }
}
const fromText = [];
for (const line of raw.split(/\r?\n/)) {
  const match = /^test ([A-Za-z0-9_:]+) \.\.\. (ok|FAILED|ignored)$/.exec(line.trim());
  if (match) fromText.push({ name: match[1], status: match[2] === "ok" ? "ok" : match[2] });
}
const cases = fromJson.length ? fromJson : fromText;

const summaryMatch = /test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored/.exec(raw);

// The ten numbered checks the review asked for, mapped onto the test functions
// that discharge them. Two tests can cover one check (a failure and its retry),
// and the remaining four entries are supporting proof for the same mechanism.
const CHECKLIST = [
  ["1. FinishRound 正常落库", ["finish_round_reaches_the_database"]],
  ["2. SkipBreak 正常落库", ["skip_break_reaches_the_database"]],
  ["3. 休息自然结束正常落库", ["a_break_that_runs_out_reaches_the_database"]],
  ["4. 同一 tick 内结束旧轮并开启新轮，旧记录不丢失", ["a_round_ended_in_the_same_tick_as_the_next_one_starts_is_not_lost"]],
  ["5. 重复完成事件只写入一次", ["a_duplicate_completion_event_is_written_once"]],
  ["6. SQLite 写入失败后能够重试", ["a_failed_write_keeps_the_round_for_a_retry", "a_store_that_fails_leaves_the_event_queued_and_a_later_success_drains_it"]],
  ["7. 关闭并重启后，完成轮次和累计时长正确恢复", ["a_restart_restores_rounds_and_total_study_time"]],
  ["8. 重启后创建新轮次，不与历史 session_id 冲突", ["a_round_after_a_restart_never_reuses_a_stored_session_id"]],
  ["9. 多个待持久化事件不会互相覆盖", ["two_pending_events_do_not_overwrite_each_other"]],
  ["10. 已确认成功的完成记录在程序重启后仍存在", ["a_confirmed_record_survives_a_restart"]]
];

const supporting = [
  ["A. 旧库没有序号计数器时按已存最大序号播种（支撑第 8 项）", ["a_database_with_rows_but_no_serial_adopts_its_high_water_mark"]],
  ["B. 展示摘要与待持久化队列相互独立（支撑 P0-1 解耦）", ["the_display_summary_and_the_pending_queue_are_independent"]],
  ["C. 丢弃待持久化队列不影响展示摘要（支撑 P0-1 解耦）", ["discarding_pending_rounds_empties_the_queue_but_not_the_display"]]
];

const byName = new Map(cases.map((c) => [c.name.replace(/^persistence_regression::/, ""), c]));
const verify = (entries, label) =>
  entries.map(([requirement, tests]) => {
    const results = tests.map((t) => {
      const hit = byName.get(t);
      return {
        test: t,
        status: hit ? hit.status : "MISSING",
        ...(hit?.execTimeSec !== undefined ? { execTimeSec: hit.execTimeSec } : {})
      };
    });
    const ok = results.every((r) => r.status === "ok");
    return { requirement, kind: label, ok, results };
  });

const checklist = verify(CHECKLIST, "required");
const support = verify(supporting, "supporting");

const expected = new Set([...CHECKLIST, ...supporting].flatMap(([, tests]) => tests));
const unaccounted = cases
  .map((c) => c.name.replace(/^persistence_regression::/, ""))
  .filter((name) => !expected.has(name));

const report = {
  generatedAt: new Date().toISOString(),
  suite: "persistence_regression",
  command: "cargo test --test persistence_regression",
  environment: {
    platform: process.platform,
    arch: process.arch,
    note: "Runs against a real SQLite file in a temporary directory; no mocked store."
  },
  exitCode,
  summary: summaryMatch
    ? {
        result: summaryMatch[1],
        passed: Number(summaryMatch[2]),
        failed: Number(summaryMatch[3]),
        ignored: Number(summaryMatch[4])
      }
    : { result: exitCode === 0 ? "ok" : "FAILED", passed: cases.filter((c) => c.status === "ok").length, failed: cases.filter((c) => c.status !== "ok").length, ignored: 0 },
  checklist: {
    requiredPassed: checklist.filter((c) => c.ok).length,
    requiredTotal: checklist.length,
    supportingPassed: support.filter((c) => c.ok).length,
    supportingTotal: support.length,
    items: [...checklist, ...support]
  },
  unaccountedTests: unaccounted,
  rawOutput: raw.trim()
};

const file = path.join(artifacts, "persistence-regression.json");
await writeFile(file, JSON.stringify(report, null, 2));

console.log(`wrote ${file}`);
console.log(
  `required ${report.checklist.requiredPassed}/${report.checklist.requiredTotal}`,
  `| supporting ${report.checklist.supportingPassed}/${report.checklist.supportingTotal}`,
  `| tests ${report.summary.passed} passed / ${report.summary.failed} failed`
);
for (const item of report.checklist.items) {
  console.log("  ", item.ok ? "PASS" : "FAIL", item.requirement, `(${item.results.map((r) => r.status).join(", ")})`);
}
if (unaccounted.length) console.log("  unaccounted:", unaccounted.join(", "));
process.exit(report.summary.failed === 0 && report.checklist.requiredPassed === report.checklist.requiredTotal ? 0 : 1);
