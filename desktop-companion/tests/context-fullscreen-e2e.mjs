/**
 * Fullscreen verdict acceptance.
 *
 * Drives `fixture_window.exe`, which creates a real window of a requested kind,
 * and asserts on how the production rule judges it. Every case below is a window
 * that genuinely exists on screen for the duration of the check — nothing here
 * feeds hand-written rectangles into the rule.
 *
 * Run: node tests/context-fullscreen-e2e.mjs
 */
import { execFile } from "node:child_process";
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
    shell: false,
  });
  if (!existsSync(FIXTURE) || !existsSync(PROBE)) {
    throw new Error("binaries missing after build");
  }
}

/** Run the fixture and parse its single JSON line. */
async function fixture(args, timeout = 30_000) {
  const { stdout } = await execFileAsync(FIXTURE, args, { timeout });
  const line = stdout
    .split(/\r?\n/)
    .map((entry) => entry.trim())
    .filter((entry) => entry.startsWith("{"))
    .pop();
  if (!line) throw new Error(`fixture produced no JSON for ${args.join(" ")}`);
  return JSON.parse(line);
}

/** Run the probe and parse its single JSON line. */
async function probe(args, timeout = 30_000) {
  const { stdout } = await execFileAsync(PROBE, args, { timeout });
  const line = stdout
    .split(/\r?\n/)
    .map((entry) => entry.trim())
    .filter((entry) => entry.startsWith("{"))
    .pop();
  if (!line) throw new Error(`probe produced no JSON for ${args.join(" ")}`);
  return JSON.parse(line);
}

function sameRect(a, b) {
  return a.left === b.left && a.top === b.top && a.right === b.right && a.bottom === b.bottom;
}

function describeRect(rect) {
  return `${rect.width}×${rect.height}@(${rect.left},${rect.top})`;
}

async function main() {
  await build();

  // --- environment -----------------------------------------------------
  const monitorsOutput = await probe(["--whitelist"]); // any cheap call to prove the probe runs
  check("探针可执行", monitorsOutput !== null, "ok");

  const normalProbe = await fixture(["--kind", "normal"]);

  // --- 1. ordinary window ----------------------------------------------
  {
    const result = await fixture(["--kind", "normal"]);
    check(
      "1 普通窗口不判为全屏",
      result.fullscreen === false && result.zoomed === false && result.minimized === false,
      { fullscreen: result.fullscreen, frame: describeRect(result.frame) }
    );
    check(
      "1 普通窗口小于显示器",
      result.frame.width < result.monitor.width && result.frame.height < result.monitor.height,
      { frame: describeRect(result.frame), monitor: describeRect(result.monitor) }
    );
  }

  // --- 2. maximised window ---------------------------------------------
  {
    const result = await fixture(["--kind", "maximized"]);
    check(
      "2 最大化窗口不误判为全屏",
      result.fullscreen === false,
      { fullscreen: result.fullscreen, zoomed: result.zoomed, frame: describeRect(result.frame) }
    );
    check("2 最大化窗口 IsZoomed 为真", result.zoomed === true, result.zoomed);
    // The decisive evidence for not using the work area: a maximised window
    // exactly fills rcWork, so a work-area comparison would call it fullscreen.
    check(
      "2 若改用工作区矩形则会误判（证明必须用显示器矩形）",
      result.fullscreenIfWorkArea === true,
      { workArea: describeRect(result.workArea), frame: describeRect(result.frame) }
    );
    check(
      "2 最大化窗口恰好填满工作区（非显示器）",
      sameRect(result.frame, result.workArea) && !sameRect(result.workArea, result.monitor),
      { frame: describeRect(result.frame), workArea: describeRect(result.workArea) }
    );
  }

  // --- 3. borderless fullscreen ----------------------------------------
  {
    const result = await fixture(["--kind", "fullscreen"]);
    check(
      "3 无边框全屏正确识别",
      result.fullscreen === true,
      { fullscreen: result.fullscreen, frame: describeRect(result.frame) }
    );
    check(
      "3 全屏窗口矩形与显示器矩形完全一致",
      sameRect(result.frame, result.monitor),
      { frame: describeRect(result.frame), monitor: describeRect(result.monitor) }
    );
    check("3 全屏窗口 IsZoomed 为假", result.zoomed === false, result.zoomed);
    // Mirror of the maximised case: the work area is shorter than the window, so
    // a work-area comparison would call real fullscreen *not* fullscreen.
    check(
      "3 若改用工作区矩形则会漏判（证明必须用显示器矩形）",
      result.fullscreenIfWorkArea === false,
      { workArea: describeRect(result.workArea), frame: describeRect(result.frame) }
    );
  }

  // --- 4. almost fullscreen --------------------------------------------
  {
    const short = await fixture(["--kind", "near-fullscreen", "--inset", "12"]);
    check(
      "4 差 12px 未覆盖显示器不判为全屏",
      short.fullscreen === false,
      { frame: describeRect(short.frame), monitor: describeRect(short.monitor) }
    );

    // Pin down the tolerance itself rather than trusting the constant.
    const inside = await fixture(["--kind", "near-fullscreen", "--inset", "2"]);
    check(
      "4 差 2px 落在 4px 容差内，判为全屏",
      inside.fullscreen === true,
      { frame: describeRect(inside.frame), monitor: describeRect(inside.monitor) }
    );

    const outside = await fixture(["--kind", "near-fullscreen", "--inset", "6"]);
    check(
      "4 差 6px 超出 4px 容差，不判为全屏",
      outside.fullscreen === false,
      { frame: describeRect(outside.frame), monitor: describeRect(outside.monitor) }
    );
  }

  // --- 6. multi-monitor -------------------------------------------------
  const secondary = await fixture(["--kind", "fullscreen", "--monitor", "1"]);
  {
    const primary = normalProbe.monitor;
    check(
      "6 检测到多显示器且矩形不同",
      secondary.monitor.width !== primary.width || secondary.monitor.left !== primary.left,
      { primary: describeRect(primary), secondary: describeRect(secondary.monitor) }
    );
    check(
      "6 副屏全屏正确识别",
      secondary.fullscreen === true,
      { fullscreen: secondary.fullscreen, frame: describeRect(secondary.frame) }
    );
    check(
      "6 副屏矩形按副屏计算而非主屏",
      sameRect(secondary.frame, secondary.monitor) &&
        sameRect(secondary.monitor, secondary.requestedMonitor),
      {
        frame: describeRect(secondary.frame),
        monitor: describeRect(secondary.monitor),
        requested: describeRect(secondary.requestedMonitor),
      }
    );
    check(
      "6 副屏左边界不为 0（确实在第二块屏上）",
      secondary.monitor.left > 0,
      describeRect(secondary.monitor)
    );

    const secondaryMax = await fixture(["--kind", "maximized", "--monitor", "1"]);
    check(
      "6 副屏最大化同样不误判全屏",
      secondaryMax.fullscreen === false && secondaryMax.fullscreenIfWorkArea === true,
      {
        fullscreen: secondaryMax.fullscreen,
        fullscreenIfWorkArea: secondaryMax.fullscreenIfWorkArea,
        frame: describeRect(secondaryMax.frame),
      }
    );
  }

  // --- 5. 125% DPI ------------------------------------------------------
  {
    const aware = await fixture(["--kind", "fullscreen", "--monitor", "0"]);
    check(
      "5 缩放屏上全屏正确识别（DPI 感知）",
      aware.fullscreen === true && aware.dpiAwareness === "per-monitor-v2",
      { fullscreen: aware.fullscreen, dpi: aware.windowDpi, monitor: describeRect(aware.monitor) }
    );

    const unaware = await fixture(["--kind", "fullscreen", "--monitor", "0", "--dpi", "unaware"]);
    // On a scaled monitor a DPI-unaware process is handed monitor rectangles in a
    // different coordinate space, so the comparison fails. Recording that here is
    // what justifies the DPI call in the sensor constructor.
    const scaled = aware.monitor.width !== unaware.monitor.width;
    check(
      "5 非DPI感知时显示器矩形被虚拟化（证明 DPI 感知是必需的）",
      scaled,
      {
        awareMonitor: describeRect(aware.monitor),
        unawareMonitor: describeRect(unaware.monitor),
        unawareFrame: describeRect(unaware.frame),
      }
    );
    check(
      "5 非DPI感知导致真全屏被漏判",
      unaware.fullscreen === false,
      { fullscreen: unaware.fullscreen, frame: describeRect(unaware.frame) }
    );
    if (scaled) {
      const ratio = aware.monitor.width / unaware.monitor.width;
      check(
        "5 虚拟化比例与缩放倍率一致（约 1.25）",
        Math.abs(ratio - 1.25) < 0.02,
        { ratio: Number(ratio.toFixed(4)) }
      );
    }
  }

  // --- 7. minimised -----------------------------------------------------
  {
    const result = await fixture(["--kind", "minimized"]);
    check(
      "7 最小化窗口不判为全屏",
      result.fullscreen === false && result.minimized === true,
      { fullscreen: result.fullscreen, minimized: result.minimized, frame: describeRect(result.frame) }
    );
  }

  // --- summary ----------------------------------------------------------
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
