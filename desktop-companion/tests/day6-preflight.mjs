import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "..", "..");
const artifacts = path.join(root, "desktop-companion", "tests", "artifacts", "v04-day6");
mkdirSync(artifacts, { recursive: true });

const git = (args) =>
  execFileSync("git", args, { cwd: root, encoding: "utf8" }).replace(/\r\n/g, "\n");

const branch = git(["rev-parse", "--abbrev-ref", "HEAD"]).trim();
const head = git(["rev-parse", "HEAD"]).trim();
const log = git(["log", "-6", "--format=%H %s"]).trim();
const status = git(["status", "--porcelain"]).trim();
const entries = status
  ? status.split("\n").map((line) => ({ code: line.slice(0, 2), path: line.slice(3) }))
  : [];

const modified = entries.filter((entry) => entry.code !== "??").map((entry) => entry.path);
const lineEndingOnly = [];
const contentChanges = [];
for (const file of modified) {
  try {
    execFileSync("git", ["diff", "--ignore-cr-at-eol", "--quiet", "--", file], { cwd: root });
    lineEndingOnly.push(file);
  } catch {
    contentChanges.push(file);
  }
}

const report = {
  capturedAt: new Date().toISOString(),
  branch,
  head,
  log: log.split("\n"),
  counts: {
    dirty: entries.length,
    untracked: entries.filter((entry) => entry.code === "??").length,
    modified: modified.length,
    lineEndingOnly: lineEndingOnly.length,
    contentChanges: contentChanges.length
  },
  lineEndingOnly,
  contentChanges,
  entries
};

writeFileSync(
  path.join(artifacts, "preflight-git-state.json"),
  JSON.stringify(report, null, 2)
);

const lines = [
  "# Day 6 preflight git state",
  `captured_at=${report.capturedAt}`,
  `branch=${branch}`,
  `head=${head}`,
  "",
  "## recent commits",
  ...report.log,
  "",
  "## counts",
  ...Object.entries(report.counts).map(([key, value]) => `${key}=${value}`),
  "",
  "## git status --porcelain",
  status || "(clean)",
  "",
  "## line-ending-only tracked modifications",
  ...(lineEndingOnly.length ? lineEndingOnly : ["(none)"]),
  "",
  "## content-changing tracked modifications",
  ...(contentChanges.length ? contentChanges : ["(none)"])
];
writeFileSync(path.join(artifacts, "preflight-git-state.txt"), `${lines.join("\n")}\n`);

console.log(JSON.stringify(report.counts, null, 2));
