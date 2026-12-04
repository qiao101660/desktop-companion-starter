/**
 * Self-window acceptance.
 *
 * Three things are verified here, each against the real thing rather than a
 * stub:
 *
 * 1. A window owned by the measuring process is classified `self_window`, and the
 *    same window claimed by another process id is not. The discriminator is the
 *    process id, never the window title or the executable name.
 * 2. The live foreground path sees a window that is genuinely in front.
 * 3. The 30 s tolerance keeps a study session running while the companion's own
 *    window holds focus, and only gives up after it expires.
 *
 * Run: node tests/context-self-window-e2e.mjs
 */
import { execFile, spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import path from "node:path";
import { promisify } from "node:util";

const execFileAsync = promisify(execFile);

const HERE = path.dirname(fileURLToPath(import.meta.url));
const TAURI_DIR = path.join(HERE, "..", "src-tauri");
const BIN_DIR = path.join(TAURI_DIR, "target", "debug");
const FIXTURE = path.join(BIN_DIR, "fixture_window.exe");
const PROBE = path.join(BIN_DIR, "context_probe.exe");

const GRACE_SECONDS = 30;

const checks = [];
const passed = [];
const failed = [];

function check(name, ok, detail) {
  checks.push({ name, ok: Boolean(ok), detail });
  if (ok) passed.push(name);
  else failed.push(`${name}: ${JSON.stringify(detail)}`);
  console.log(`${ok ? "PASS" : "FAIL"}  ${name}${ok ? "" : `  ${JSON.stringify(detail)}`}`);
}

async function build() {
  // Always build. Guarding on "file exists" silently tests a stale binary after
  // a source change, which is a false pass waiting to happen.
  await execFileAsync("cargo", ["build", "--offline", "--bins", "--features", "acceptance-harness"], {
    cwd: TAURI_DIR,
    timeout: 600_000,
  });
  if (!existsSync(FIXTURE) || !existsSync(PROBE)) {
    throw new Error("binaries missing after build");
  }
}

function lastJson(text) {
  const line = text
    .split(/\r?\n/)
    .map((entry) => entry.trim())
    .filter((entry) => entry.startsWith("{"))
    .pop();
  return line ? JSON.parse(line) : null;
}

async function probe(args, timeout = 30_000) {
  const { stdout } = await execFileAsync(PROBE, args, { timeout });
  return lastJson(stdout);
}

/** Start a window that stays alive and hand back its first report. */
function startHeldWindow(args) {
  return new Promise((resolve, reject) => {
    const child = spawn(FIXTURE, args, { stdio: ["ignore", "pipe", "pipe"] });
    let buffer = "";
    const timer = setTimeout(() => {
      child.kill();
      reject(new Error(`fixture did not report within 10s: ${args.join(" ")}`));
    }, 10_000);
    child.stdout.on("data", (chunk) => {
      buffer += chunk.toString();
      if (buffer.includes("\n")) {
        clearTimeout(timer);
        resolve({ child, report: lastJson(buffer) });
      }
    });
    child.on("error", (error) => {
      clearTimeout(timer);
      reject(error);
    });
  });
}

async function main() {
  await build();

  // --- 1. process id decides, not the title or the file name -----------
  const held = await startHeldWindow(["--kind", "fullscreen", "--hold", "12000"]);
  const { pid, hwnd } = held.report;
  try {
    check("1 窗口构造器报告了自身 pid 与句柄", Number.isInteger(pid) && pid > 0 && hwnd !== 0, {
      pid,
      hwnd,
    });

    check(
      "1 同进程窗口自分类为 self_window",
      held.report.selfClass === "self_window",
      held.report.selfClass
    );
    check(
      "1 同一窗口换个不属于它的 pid 就不是 self_window",
      held.report.foreignClass !== "self_window",
      held.report.foreignClass
    );

    // Same window, asked again from a separate process, once claiming ownership
    // and once claiming to be someone else.
    const asOwner = await probe(["--hwnd", String(hwnd), "--self-pid", String(pid)]);
    check(
      "1 外部进程以所有者身份查询得到 self_window",
      asOwner?.foreground?.kind === "self_window",
      asOwner?.foreground
    );
    check(
      "1 self_window 归类不依赖窗口标题",
      asOwner?.foreground?.kind === "self_window" &&
        !JSON.stringify(asOwner).toLowerCase().includes("fixture"),
      asOwner?.foreground
    );

    const asStranger = await probe(["--hwnd", String(hwnd), "--self-pid", "4"]);
    check(
      "1 同窗口在他人眼中不是 self_window 也不是 study",
      asStranger?.foreground?.kind === "other",
      asStranger?.foreground
    );
    check(
      "1 判定依据是 pid 而非可执行文件名",
      asStranger?.exe === "fixture_window.exe" &&
        asOwner?.exe === null,
      { ownerExe: asOwner?.exe, strangerExe: asStranger?.exe }
    );

    // --- 2. live foreground path ---------------------------------------
    const live = await probe(["--once"]);
    check(
      "2 实时前台采样可读到窗口",
      live !== null && live.foreground !== undefined,
      live?.foreground
    );
    check(
      "2 实时采样的前台不是学习软件（构造器窗口在前台）",
      live?.foreground?.kind !== "study",
      live?.foreground
    );
    if (held.report.isForegroundNow) {
      check(
        "2 实时前台采样命中构造器窗口本身",
        live?.foreground?.kind === "other" && live?.foreground?.exe === "fixture_window.exe",
        { foreground: live?.foreground }
      );
      check(
        "2 实时前台路径独立识别出全屏",
        live?.fullscreen === true,
        live?.fullscreen
      );
    } else {
      check("2 实时前台采样命中构造器窗口本身", false, "fixture window was not foreground");
    }
  } finally {
    held.child.kill();
  }

  // --- 3. grace tolerance ---------------------------------------------
  const rows = (
    await execFileAsync(PROBE, ["--grace-timeline", "--grace", String(GRACE_SECONDS)], {
      timeout: 30_000,
    })
  ).stdout
    .split(/\r?\n/)
    .map((entry) => entry.trim())
    .filter((entry) => entry.startsWith("{"))
    .map((entry) => JSON.parse(entry));

  check("3 容忍时间线返回 10 个采样", rows.length === 10, rows.length);
  if (rows.length === 10) {
    const at = (seconds) => rows.find((row) => row.atMs === seconds * 1000);
    const s0 = at(0);
    const s10 = at(10);
    const s29 = at(29);
    const s30 = at(30);
    const s31 = at(31);
    const s45 = at(45);
    const s46 = at(46);
    const s50 = at(50);
    const s80 = at(80);
    const s120 = at(120);

    check(
      "3 刚获得焦点即在容忍期内（不立即中断）",
      s0?.state === "within_grace" && s0?.sessionContinues === true,
      s0
    );
    check(
      "3 10 秒时仍在容忍期内",
      s10?.state === "within_grace" && s10.heldMs === 10_000,
      s10
    );
    check(
      "3 29 秒时仍在容忍期内",
      s29?.state === "within_grace" && s29.sessionContinues === true,
      s29
    );
    check(
      "3 恰好 30 秒仍算容忍（规则是「超过」才中断）",
      s30?.state === "within_grace" && s30.heldMs === 30_000 && s30.sessionContinues === true,
      s30
    );
    check(
      "3 31 秒超出容忍，学习计时中断",
      s31?.state === "beyond_grace" && s31.sessionContinues === false,
      s31
    );
    check(
      "3 容忍期越界后分类仍是 self_window（不退化为 other）",
      s31?.foreground?.kind === "self_window",
      s31?.foreground
    );

    // --- 4. returning to a study window ---------------------------------
    check(
      "4 回到学习软件后状态为 not_self",
      s45?.state === "not_self" && s45?.foreground?.kind === "study",
      s45
    );
    check(
      "4 回到学习软件时发出问候",
      s45?.greeted === true,
      s45?.greeted
    );
    check(
      "4 再次回到自身窗口时容忍时间从零重新计时",
      s46?.state === "within_grace" && s46?.heldMs === 0,
      s46
    );
    check(
      "4 恢复学习窗口后学习计时继续",
      s46?.sessionContinues === true,
      s46?.sessionContinues
    );

    // --- 5. no repeated greetings ---------------------------------------
    check(
      "5 自身窗口从不触发问候",
      rows.filter((row) => row.foreground.kind === "self_window").every((row) => row.greeted === false),
      rows.filter((row) => row.foreground.kind === "self_window").map((row) => row.greeted)
    );
    check(
      "5 冷却期内的第二次学习采样不重复问候",
      s50?.greeted === false,
      { atMs: s50?.atMs, greeted: s50?.greeted }
    );
    check(
      "5 整条 120 秒时间线只问候一次",
      rows.filter((row) => row.greeted === true).length === 1,
      rows.filter((row) => row.greeted === true).length
    );

    check(
      "5 长时间停留在自身窗口最终越界",
      s80?.state === "within_grace" || s120?.state === "beyond_grace",
      { s80: s80?.state, s120: s120?.state }
    );
    check(
      "5 持续自窗口 120 秒后确实越界",
      s120?.state === "beyond_grace" && s120?.heldMs === 40_000,
      s120
    );
  }

  console.log("");
  console.log(`${passed.length}/${checks.length} 通过，${failed.length} 失败`);
  if (failed.length) {
    console.log("");
    for (const failure of failed) console.log(`  ${failure}`);
  }
  process.exit(failed.length ? 1 : 0);
}

main().catch((error) => {
  console.error(error);
  process.exit(2);
});
