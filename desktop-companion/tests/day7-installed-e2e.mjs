// Day 7.3: the installed NSIS package, not the development build.
//
// Covers stock-sandbox first launch, embedded-asset page load, renderer/GPU
// children, DPI awareness, release-build per-pixel hit testing, idle resource
// sampling, same-version reinstall, uninstall and user-data retention.
import { execFile, spawn } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdir, readFile, readdir, stat, writeFile } from "node:fs/promises";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { launchPreview, wait } from "./lib/browser.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const artifacts = path.join(here, "artifacts", "v04-day7");
await mkdir(artifacts, { recursive: true });

const localAppData = process.env.LOCALAPPDATA;
const roamingAppData = process.env.APPDATA;
const installDir = path.join(localAppData, "Desktop Companion");
const installedExe = path.join(installDir, "desktop-companion.exe");
const uninstaller = path.join(installDir, "uninstall.exe");
const installer = path.join(
  here,
  "..",
  "src-tauri",
  "target",
  "release",
  "bundle",
  "nsis",
  "Desktop Companion_0.1.0_x64-setup.exe"
);
const dataDir = path.join(roamingAppData, "com.personal.desktopcompanion");
const profileDir = path.join(process.env.TEMP ?? ".", "usagi-day7-installed-profile");

const checks = [];
function record(name, ok, detail = null) {
  checks.push({ name, ok, detail });
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail ? ` ${JSON.stringify(detail)}` : ""}`);
}

async function step(name, fn) {
  try {
    const detail = await fn();
    record(name, true, detail ?? null);
    return { ok: true, detail };
  } catch (error) {
    record(name, false, { error: String(error?.message ?? error) });
    return { ok: false, error };
  }
}

function exec(command, args, timeout = 180000) {
  return new Promise((resolve, reject) => {
    execFile(command, args, { timeout, windowsHide: true }, (error, stdout, stderr) => {
      if (error) reject(new Error(`${command}: ${stderr || error.message}`));
      else resolve(stdout);
    });
  });
}

async function powershell(script, args = []) {
  const output = await exec(
    "powershell.exe",
    ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", path.join(artifacts, script), ...args],
    60000
  );
  const line = output.trim().split(/\r?\n/).filter(Boolean).pop();
  return JSON.parse(line);
}

async function sqliteSummary(file) {
  const script = [
    "import json,sqlite3,sys",
    "con=sqlite3.connect(sys.argv[1])",
    "cur=con.cursor()",
    "print(json.dumps({'integrity':cur.execute('PRAGMA integrity_check').fetchone()[0],'rows':cur.execute('SELECT COUNT(*) FROM rounds').fetchone()[0]}))",
    "con.close()"
  ].join("\n");
  const output = await exec("python", ["-c", script, file], 30000);
  return JSON.parse(output.trim().split(/\r?\n/).pop());
}

async function fileSha(file) {
  const bytes = await readFile(file);
  return createHash("sha256").update(bytes).digest("hex");
}

async function fileSize(file) {
  try {
    return (await stat(file)).size;
  } catch {
    return 0;
  }
}

async function installedFiles() {
  try {
    const names = await readdir(installDir);
    const out = [];
    for (const name of names) {
      const file = path.join(installDir, name);
      const info = await stat(file);
      if (info.isFile()) out.push({ name, size: info.size });
    }
    return out.sort((a, b) => a.name.localeCompare(b.name));
  } catch {
    return [];
  }
}

async function webviewChildren() {
  const script = `
    Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" -ErrorAction SilentlyContinue |
      Where-Object { $_.CommandLine -and $_.CommandLine -like '*desktop-companion.exe*' } |
      ForEach-Object {
        $type = 'browser'
        if ($_.CommandLine -match '--type=renderer') { $type = 'renderer' }
        elseif ($_.CommandLine -match '--type=gpu-process') { $type = 'gpu' }
        [pscustomobject]@{ pid = $_.ProcessId; type = $type }
      } | ConvertTo-Json -Compress
  `;
  const output = await exec("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", script]);
  if (!output.trim()) return [];
  const parsed = JSON.parse(output.trim());
  return Array.isArray(parsed) ? parsed : [parsed];
}

async function waitForPort(port, timeout = 120000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(`http://127.0.0.1:${port}/json/version`, {
        signal: AbortSignal.timeout(1500)
      });
      if (response.ok) return true;
    } catch {
      // not up yet
    }
    await wait(400);
  }
  return false;
}

async function reapBare(pid) {
  await exec("taskkill.exe", ["/F", "/T", "/PID", String(pid)]).catch(() => {});
  const script = `
    $needle = ${JSON.stringify(path.join(localAppData, "com.personal.desktopcompanion", "EBWebView").toLowerCase())}
    Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe'" -ErrorAction SilentlyContinue |
      Where-Object { $_.CommandLine -and $_.CommandLine.ToLower().Contains($needle) } |
      ForEach-Object { try { Stop-Process -Id $_.ProcessId -Force -ErrorAction Stop } catch {} }
  `;
  await exec("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", script]).catch(() => {});
}

async function idleMetrics(pid, seconds = 30) {
  const script = `
    $pidValue = ${pid}
    $start = Get-Process -Id $pidValue
    $cpu0 = $start.TotalProcessorTime.TotalMilliseconds
    $t0 = Get-Date
    $samples = @()
    for ($i = 0; $i -lt ${seconds / 3}; $i++) {
      Start-Sleep -Seconds 3
      $p = Get-Process -Id $pidValue -ErrorAction SilentlyContinue
      if (-not $p) { break }
      $gpu = $null
      try {
        $gpu = (Get-Counter '\\GPU Engine(*)\\Utilization Percentage' -ErrorAction Stop).CounterSamples |
          Where-Object { $_.InstanceName -like ('*pid_' + $pidValue + '*') } |
          Measure-Object -Property CookedValue -Sum
      } catch {}
      $samples += [pscustomobject]@{
        workingSet = $p.WorkingSet64
        privateBytes = $p.PrivateMemorySize64
        cpuMs = $p.TotalProcessorTime.TotalMilliseconds
        gpuPercent = if ($gpu) { [math]::Round($gpu.Sum, 2) } else { $null }
      }
    }
    $end = Get-Process -Id $pidValue -ErrorAction SilentlyContinue
    $cores = [Environment]::ProcessorCount
    $elapsed = ((Get-Date) - $t0).TotalMilliseconds
    $cpuDelta = if ($end) { $end.TotalProcessorTime.TotalMilliseconds - $cpu0 } else { $null }
    [ordered]@{
      seconds = [math]::Round($elapsed / 1000, 1)
      cores = $cores
      cpuPercent = if ($null -ne $cpuDelta -and $elapsed -gt 0) { [math]::Round(($cpuDelta / ($elapsed * $cores)) * 100, 2) } else { $null }
      workingSetMax = ($samples | Measure-Object workingSet -Maximum).Maximum
      privateBytesMax = ($samples | Measure-Object privateBytes -Maximum).Maximum
      gpuPercentMax = ($samples | ForEach-Object { $_.gpuPercent } | Where-Object { $null -ne $_ } | Measure-Object -Maximum).Maximum
      sampleCount = $samples.Count
    } | ConvertTo-Json -Compress
  `;
  const output = await exec("powershell.exe", ["-NoProfile", "-NonInteractive", "-Command", script], 120000);
  return JSON.parse(output.trim().split(/\r?\n/).pop());
}

async function captureWindow(name, info) {
  return powershell("capture-region.ps1", [
    "-X",
    String(info.x),
    "-Y",
    String(info.y),
    "-Width",
    String(Math.max(1, info.width)),
    "-Height",
    String(Math.max(1, info.height)),
    "-OutFile",
    path.join(artifacts, name)
  ]).catch(() => null);
}

let app = null;
let currentPort = 9491;
let releasePage = null;

try {
  await exec("taskkill.exe", ["/F", "/IM", "desktop-companion.exe"]).catch(() => {});
  await reapBare(0);
  await wait(1000);

  record(
    "installed_package_exists",
    (await fileSize(installedExe)) > 0,
    { installedExe, installer, installerBytes: await fileSize(installer) }
  );
  const files = await installedFiles();
  record(
    "installer_contains_only_product_and_uninstaller",
    files.length === 2 &&
      files.some((file) => file.name === "desktop-companion.exe") &&
      files.some((file) => file.name === "uninstall.exe"),
    files
  );

  const dbBefore = await sqliteSummary(path.join(dataDir, "study-history.sqlite3"));
  record("pre_existing_user_data_is_readable", dbBefore.integrity === "ok", dbBefore);

  await step("first_launch_without_arguments_uses_stock_sandbox", async () => {
    try {
      app = spawn(installedExe, [], {
        cwd: installDir,
        stdio: "ignore",
        windowsHide: true,
        env: { ...process.env, USAGI_GPU_FALLBACK: "0" }
      });
      await wait(18000);
      if (app.exitCode !== null) throw new Error(`exited early with ${app.exitCode}`);
      const info = await powershell("window-info.ps1", ["-ProcessId", String(app.pid)]);
      const children = await webviewChildren();
      await captureWindow("day7-installed-bare-desktop.png", info);
      if (!info.found) throw new Error("no visible window");
      if (info.title !== "Desktop Companion") throw new Error(`title=${info.title}`);
      if (info.dpiAwareness !== 2) throw new Error(`dpi awareness=${info.dpiAwareness}`);
      if (!children.some((child) => child.type === "renderer"))
        throw new Error(`no renderer: ${JSON.stringify(children)}`);
      if (!children.some((child) => child.type === "gpu"))
        throw new Error(`no GPU process: ${JSON.stringify(children)}`);
      return { info, children };
    } finally {
      if (app) await reapBare(app.pid);
      app = null;
      await wait(1500);
    }
  });

  await step("release_loads_embedded_page_in_stock_sandbox", async () => {
    app = spawn(
      installedExe,
      [
        `--debug-port=${currentPort}`,
        `--profile-dir=${profileDir}`,
        "--force-scene=study"
      ],
      {
        cwd: installDir,
        stdio: "ignore",
        windowsHide: true,
        env: { ...process.env, USAGI_GPU_FALLBACK: "0" }
      }
    );
    if (!(await waitForPort(currentPort))) throw new Error("DevTools port never opened");
    releasePage = await launchPreview({ attach: true, debugPort: currentPort, artifacts });
    await releasePage.waitFor(
      `!!window.__TAURI_INTERNALS__ && !!document.querySelector("canvas") && document.title.length > 0`,
      "embedded page",
      60000
    );
    const targets = await (await fetch(`http://127.0.0.1:${currentPort}/json/list`)).json();
    const target = targets.find((entry) => entry.type === "page");
    const version = await (await fetch(`http://127.0.0.1:${currentPort}/json/version`)).json();
    const children = await webviewChildren();
    const info = await powershell("window-info.ps1", ["-ProcessId", String(app.pid)]);
    await releasePage.screenshot("day7-installed-page.png");
    if (!target?.url || target.url.startsWith("about:blank"))
      throw new Error(`page url=${target?.url}`);
    if (!children.some((child) => child.type === "renderer")) throw new Error("no renderer");
    if (!children.some((child) => child.type === "gpu")) throw new Error("no GPU process");
    if (info.found) await captureWindow("day7-installed-window.png", info);
    return {
      url: target.url,
      title: target.title,
      browser: version.Browser,
      children,
      info
    };
  });

  if (!releasePage) throw new Error("release page never loaded; dependent checks skipped");
  await releasePage.waitFor(`!!window.__TAURI_INTERNALS__`, "IPC", 30000);

  await step("release_per_pixel_hit_testing_works", async () => {
    const enabled = await releasePage.evaluate(
      `window.__TAURI_INTERNALS__.invoke("window_set_pixel_click_through", { enabled: true })`
    );
    if (!enabled.pixelClickThrough) throw new Error("pixel mode did not enable");
    let ready = false;
    for (let i = 0; i < 60; i += 1) {
      const status = await releasePage.evaluate(
        `window.__TAURI_INTERNALS__.invoke("window_get_status")`
      );
      if (status.hitMaskReady) {
        ready = true;
        break;
      }
      await wait(200);
    }
    if (!ready) throw new Error("release never published a hit mask");
    const info = await powershell("window-info.ps1", ["-ProcessId", String(app.pid)]);
    const corner = await powershell("hit-test.ps1", [
      "-ProcessId",
      String(app.pid),
      "-X",
      String(info.x + 4),
      "-Y",
      String(info.y + 4)
    ]);
    const center = await powershell("hit-test.ps1", [
      "-ProcessId",
      String(app.pid),
      "-X",
      String(info.x + Math.round(info.width / 2)),
      "-Y",
      String(info.y + Math.round(info.height * 0.55))
    ]);
    await releasePage.evaluate(
      `window.__TAURI_INTERNALS__.invoke("window_set_pixel_click_through", { enabled: false })`
    );
    if (corner.result !== -1) throw new Error(`corner=${corner.result}`);
    if (center.result !== 1) throw new Error(`center=${center.result}`);
    return { corner: corner.result, center: center.result, info };
  });

  const metrics = await idleMetrics(app.pid, 30);
  record("idle_resource_sample_recorded", metrics.sampleCount > 0, metrics);

  await step("release_quits_cleanly_and_checkpoints_user_data", async () => {
    const request = releasePage
      .evaluate(`window.__TAURI_INTERNALS__.invoke("app_quit")`)
      .catch(() => {});
    await Promise.race([request, wait(3000)]);
    const deadline = Date.now() + 25000;
    while (Date.now() < deadline && app.exitCode === null) await wait(250);
    if (app.exitCode === null) throw new Error("app did not exit");
    const code = app.exitCode;
    app = null;
    await wait(800);
    const wal = await fileSize(path.join(dataDir, "study-history.sqlite3-wal"));
    if (wal > 0) throw new Error(`WAL not checkpointed: ${wal}`);
    const db = await sqliteSummary(path.join(dataDir, "study-history.sqlite3"));
    return { code, walBytes: wal, rows: db.rows };
  });

  await step("same_version_reinstall_keeps_user_data", async () => {
    const dbBefore = await sqliteSummary(path.join(dataDir, "study-history.sqlite3"));
    const exeHash = await fileSha(installedExe);
    const installerRun = await exec(installer, ["/S"]);
    void installerRun;
    await wait(1500);
    const filesAfter = await installedFiles();
    const dbAfter = await sqliteSummary(path.join(dataDir, "study-history.sqlite3"));
    const exeHashAfter = await fileSha(installedExe);
    if (filesAfter.length !== 2) throw new Error(`files after reinstall: ${JSON.stringify(filesAfter)}`);
    if (exeHashAfter !== exeHash) throw new Error("reinstall changed the executable");
    if (dbAfter.rows !== dbBefore.rows) throw new Error("reinstall changed the round count");
    return { rows: dbAfter.rows, files: filesAfter, sha256: exeHashAfter };
  });

  await step("uninstall_removes_program_but_keeps_user_data", async () => {
    const dbBefore = await sqliteSummary(path.join(dataDir, "study-history.sqlite3"));
    const shortcut = path.join(
      roamingAppData,
      "Microsoft",
      "Windows",
      "Start Menu",
      "Programs",
      "Desktop Companion.lnk"
    );
    await exec(uninstaller, ["/S"]);
    const deadline = Date.now() + 30000;
    while (Date.now() < deadline) {
      if ((await fileSize(installedExe)) === 0) break;
      await wait(400);
    }
    const installGone = (await fileSize(installedExe)) === 0;
    const dataExists = (await fileSize(path.join(dataDir, "study-history.sqlite3"))) > 0;
    const dbAfter = dataExists ? await sqliteSummary(path.join(dataDir, "study-history.sqlite3")) : null;
    const shortcutGone = (await fileSize(shortcut)) === 0;
    if (!installGone) throw new Error("installed exe still present");
    if (!dataExists || dbAfter?.rows !== dbBefore.rows)
      throw new Error(`data not retained: ${JSON.stringify(dbAfter)}`);
    if (!shortcutGone) throw new Error("Start Menu shortcut still present");
    return { installGone, dataExists, rows: dbAfter.rows, shortcutGone };
  });

  await step("clean_reinstall_reads_existing_history", async () => {
    await exec(installer, ["/S"]);
    await wait(1500);
    const filesAfter = await installedFiles();
    currentPort = 9492;
    app = spawn(
      installedExe,
      [`--debug-port=${currentPort}`, `--profile-dir=${profileDir}`, "--force-scene=study", "--headless"],
      {
        cwd: installDir,
        stdio: "ignore",
        windowsHide: true,
        env: { ...process.env, USAGI_GPU_FALLBACK: "0" }
      }
    );
    if (!(await waitForPort(currentPort))) throw new Error("DevTools port never opened");
    const page = await launchPreview({ attach: true, debugPort: currentPort, artifacts });
    await page.waitFor(`!!window.__TAURI_INTERNALS__`, "IPC after reinstall", 60000);
    const snapshot = await page.evaluate(
      `window.__TAURI_INTERNALS__.invoke("awareness_get_snapshot")`
    );
    const db = await sqliteSummary(path.join(dataDir, "study-history.sqlite3"));
    const request = page
      .evaluate(`window.__TAURI_INTERNALS__.invoke("app_quit")`)
      .catch(() => {});
    await Promise.race([request, wait(3000)]);
    const deadline = Date.now() + 20000;
    while (Date.now() < deadline && app.exitCode === null) await wait(250);
    if (app.exitCode === null) throw new Error("reinstalled app did not exit");
    app = null;
    await wait(800);
    if (filesAfter.length !== 2) throw new Error(`files: ${JSON.stringify(filesAfter)}`);
    if (db.integrity !== "ok" || snapshot.storedRounds < db.rows)
      throw new Error(`rows=${db.rows} snapshot=${snapshot.storedRounds}`);
    return { files: filesAfter, rows: db.rows, snapshotRounds: snapshot.storedRounds };
  });
} catch (error) {
  record("unexpected_fatal", false, { error: String(error?.message ?? error) });
} finally {
  if (app) await reapBare(app.pid);
}

await writeFile(
  path.join(artifacts, "day7-installed-e2e.json"),
  JSON.stringify(
    {
      capturedAt: new Date().toISOString(),
      installer,
      installerBytes: await fileSize(installer),
      installerSha256: await fileSha(installer),
      exeBytes: await fileSize(installedExe),
      checks,
      passed: checks.filter((check) => check.ok).length,
      total: checks.length
    },
    null,
    2
  )
);
const passed = checks.filter((check) => check.ok).length;
console.log(`\n${passed}/${checks.length} checks passed`);
process.exit(passed === checks.length ? 0 : 1);
