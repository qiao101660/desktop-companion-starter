// Opens the real dev server in a 240×380 viewport and checks the two states a
// user actually sees: the study dashboard and the settings sheet. This is a
// smoke check, not part of the acceptance suite — it exists because the
// acceptance scripts run against the browser mock (`__usagiAwareness`), so they
// cannot tell whether the *real* IPC transport renders at all, nor whether the
// settings sheet fits inside the drawer.
//
//   node tests/live-ui-check.mjs
//
// Needs `npm run tauri dev` (or a bare `npm run dev`) already serving 1420.
import { launchPreview, wait } from "./lib/browser.mjs";

const out = "tests/artifacts/v04";
const b = await launchPreview({ debugPort: 9463, width: 240, height: 380, artifacts: out });

let failed = 0;
const check = (name, ok, detail = "") => {
  console.log(`${ok ? "PASS" : "FAIL"}  ${name}${detail ? "  " + detail : ""}`);
  if (!ok) failed += 1;
};

try {
  await b.waitFor(
    "document.querySelector('.status-text')?.textContent?.includes('乌萨奇已就绪')",
    "应用就绪",
    25000,
  );
  await wait(2200);

  // Which transport are we on? A dev-server-only run falls back to the mock.
  const transport = JSON.parse(
    await b.evaluate(`JSON.stringify({
      tauri: !!window.__TAURI_INTERNALS__,
      mock: typeof window.__usagiAwareness,
      toggle: !!document.querySelector('[data-role="study-toggle"]')
    })`),
  );
  console.log("transport:", JSON.stringify(transport));
  check("学习面板开关存在", transport.toggle);

  // --- dashboard ---
  await b.evaluate(`document.querySelector('[data-role="study-toggle"]').click()`);
  await wait(900);
  await b.screenshot("live-01-dashboard.png");

  const dash = await b.evaluate(
    `(() => {
      const p = document.querySelector('[data-panel="study"]');
      if (!p) return null;
      const t = p.innerText.replace(/\\n/g, " | ");
      return {
        text: t,
        // The eight pieces of dashboard information from the Day 4 spec.
        // 文案在 Day 4.1 从「今日累计」改为「今天累计」；断言跟的是"有今天累计这一项"，
        // 所以两种写法都接受，避免下次换文案时又误报。
        hasToday: /今天|今日/.test(t),
        hasTarget: /目标/.test(t),
        hasPercent: /%/.test(t),
        hasRound: /轮次/.test(t),
        hasScene: /学习软件|确认中|乌萨奇的窗口|前台未知/.test(t),
      };
    })()`,
  );
  check("学习面板渲染", dash !== null);
  if (dash) {
    console.log("DASH:", dash.text);
    check("包含今日累计", dash.hasToday);
    check("包含目标", dash.hasTarget);
    check("包含百分比", dash.hasPercent);
    check("包含轮次", dash.hasRound);
    check("包含场景行", dash.hasScene);
  }

  // --- settings sheet ---
  await b.evaluate(`document.querySelector('[data-action="open-settings"]')?.click()`);
  await wait(700);
  await b.screenshot("live-02-settings.png");

  const fit = await b.evaluate(
    `(() => {
      const panel = document.querySelector('[data-panel="settings"]');
      if (!panel) return { error: "no settings panel" };
      const scroller = panel.closest(".study-drawer") || panel.parentElement;
      const box = scroller.getBoundingClientRect();
      const save = panel.querySelector('[data-action="save-settings"], .settings-save');
      const controls = [...panel.querySelectorAll("button, input")];
      const last = controls[controls.length - 1];
      const inside = (el) => {
        if (!el) return null;
        const r = el.getBoundingClientRect();
        return r.top >= box.top - 1 && r.bottom <= box.bottom + 1;
      };
      return {
        text: panel.innerText.replace(/\\n/g, " | "),
        drawer: { top: Math.round(box.top), bottom: Math.round(box.bottom) },
        toggleCount: panel.querySelectorAll('input[type="checkbox"]').length,
        lastText: last?.textContent?.trim().slice(0, 20) ?? null,
        saveInside: inside(save),
        lastInside: inside(last),
        dashboardHidden: document.querySelector('[data-panel="study"]') === null,
      };
    })()`,
  );
  check("设置面板渲染", !fit.error);
  if (!fit.error) {
    console.log("SET :", fit.text.slice(0, 500));
    console.log("FIT :", JSON.stringify(fit));
    // 5 学习软件 + 4 开关 = 9 个勾选框。少一个就说明有一行没渲染出来。
    check("设置项数量为 9", fit.toggleCount === 9, `实际 ${fit.toggleCount}`);
    // 这条是这次修的 bug：保存按钮不能被底部状态栏压住。
    check("保存按钮在抽屉可视区内", fit.saveInside === true);
    check(`最后一个控件（${fit.lastText}）未被裁掉`, fit.lastInside === true);
    // 仪表盘与设置共用一块抽屉，同屏堆叠会把内容顶出可视区。
    check("设置页打开时仪表盘让位", fit.dashboardHidden === true);
  }

  check("全程无未捕获错误", b.consoleErrors.length === 0, JSON.stringify(b.consoleErrors.slice(0, 3)));
} finally {
  await b.close();
}

console.log(failed === 0 ? "\nLIVE_UI_OK" : `\nLIVE_UI_FAILED ${failed}`);
process.exit(failed === 0 ? 0 : 1);
