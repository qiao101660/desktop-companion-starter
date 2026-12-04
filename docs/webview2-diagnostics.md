# WebView2 启动诊断（Day 4.1）

> 判定标准：**页面是否加载**，不是进程是否存活。
> 上一轮用的是「进程存活」，得出了「已修复」的结论——那个结论是错的。本文说明为什么。

- 采集时间：`2026-12-03T20:5x`（本机时间）
- 机器：Windows 11 家庭中文版，`10.0.22631`，build `22631`
- WebView2 运行时：`158.0.4370.45`（`C:\Program Files (x86)\Microsoft\EdgeWebView\Application`）
- 运行身份：普通用户，**非管理员**（`elevated: false`），session 1
- GPU 适配器：Intel Iris Xe（`32.0.101.7085`）、NVIDIA RTX 3070 Ti Laptop（`32.0.16.2114`）、两个虚拟显示适配器（GameViewer `15.6.5.199`、OrayIddDriver `17.50.19.949`），状态均为 `OK`
- 原始数据：`tests/artifacts/v04-1/webview2-diagnostics.json`
- 复现：`node tests/webview2-diagnostics.mjs`（需 `cargo build` 后、Vite 在 1420 上运行）

---

## 1. 结论

**正常沙箱模式下，本机 WebView2 不显示应用。这是一个仍然存在的阻塞项，不是已修复的缺陷。**

| 配置 | 浏览器进程 | 渲染进程 | 页面加载 | 判定 |
|---|---|---|---|---|
| A. 正常沙箱（无任何开关） | 存活 | **0** | ❌ `url: ""` | 白屏 |
| B. `--disable-gpu-sandbox` | 存活 | **0** | ❌ | 白屏 |
| C. `--in-process-gpu` | 存活 | **0** | ❌ | 白屏 |
| D. `--no-sandbox` | 存活 | 1 | ✅ 8200 ms | 正常 |
| E. `--no-sandbox --disable-gpu` | 存活 | 1 | ✅ 820 ms | 正常 |

三条推论：

1. **浏览器进程存活 ≠ 应用可见。** A/B/C 三种配置下 `desktop-companion.exe` 一直运行、DevTools 端口一直 200，但 `/json/list` 里的页面 `url` 为空、`title` 为空，且**没有任何 `--type=renderer` 子进程**。窗口是一块白矩形，`awareness:state` 事件全部投递给一个不存在的文档。
2. **需要放开沙箱的是渲染器，不是 GPU。** 只给 GPU 豁免（`--disable-gpu-sandbox`）无效；让 GPU 内联进浏览器进程（`--in-process-gpu`）也无效。只有把整个沙箱拿掉（`--no-sandbox`）才有渲染进程。
3. **与 GPU 后端无关。** 在 `--no-sandbox` 基础上分别叠加 `--disable-gpu`、`--use-angle=d3d11`、`--use-angle=swiftshader`、`--disable-gpu-watchdog`，四种都正常加载。所以这不是驱动问题、不是显卡切换问题、也不是 GPU 加速能力问题。

---

## 2. 崩溃报告

正常沙箱配置（A）留下 1 份 crashpad 转储；其余四种配置均为 0 份。

转储里的关键字符串（`%TEMP%\usagi-diag-9480-p\EBWebView\Crashpad\reports\*.dmp`）：

```text
FATAL:content\browser\gpu\gpu_data_manager_impl_private.cc:404]
  GPU process isn't usable. Goodbye.
```

`ExceptionCode = 0x80000003`（BREAKPOINT，`CHECK` 失败自杀），`Rip` 落在 `msedge.dll` 内。

这条日志与观察结果吻合：GPU 子进程起不来 → `GpuDataManagerImplPrivate` 判定 GPU 不可用 → 浏览器进程存活但不再渲染 → 没有合成器出帧，也没有可导航的渲染进程。

B/C 无转储但同样白屏，说明它们绕过了这个 `CHECK`，却仍然没拿到渲染进程——即「去掉 GPU 子进程」和「在浏览器进程里跑 GPU 线程」都不足以让渲染器起来。

---

## 3. 为什么上一轮的结论是错的

上一轮记录的开关矩阵是「14 次采样 / 500 ms」，判据是 **`msedgewebview2.exe` 的数量**。按那个判据：

```text
对照组 0/14   --disable-gpu 0/14   --in-process-gpu 14/14
--disable-gpu-sandbox 14/14   --no-sandbox 14/14
```

问题在于 `--in-process-gpu` 和 `--disable-gpu-sandbox` 的 14/14 统计的是**浏览器进程**，而这两者在本轮用「页面加载」判据衡量时都是白屏。14/14 说的是「进程没死」，不是「窗口有东西」。

这是本轮修正的一处方法论错误，不是数字造假：旧判据本身不区分这两种情况。本文所有判定改用页面加载，并同时记录进程存活数，好让两套数字并排可读。

---

## 4. 当前实现

`src-tauri/src/lib.rs`：

```rust
const BASE_FLAGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";
const FALLBACK_FLAGS: &str = "--no-sandbox";

fn wants_fallback() -> bool {
    match std::env::var("USAGI_GPU_FALLBACK").as_deref() {
        Ok("0") | Ok("off") => return false,
        Ok("1") | Ok("on") => return true,
        _ => {}
    }
    std::env::args()
        .skip(1)
        .any(|arg| arg == "--gpu-fallback" || arg.starts_with("--debug-port="))
}
```

拼装：

```rust
let mut browser_args = String::from(BASE_FLAGS);
if let Some(port) = debug_port() {
    browser_args.push_str(&format!(" --remote-debugging-port={port}"));
}
if wants_fallback() {
    browser_args.push(' ');
    browser_args.push_str(FALLBACK_FLAGS);
}
```

要点：

- **默认（双击启动，无参数）是纯正常沙箱配置**——`--no-sandbox` 不出现。这是本轮 P0-3 的主要改动。上一轮把它硬编码进 `GPU_FLAGS`，等于让所有启动都带诊断开关。
- `--gpu-fallback` 是给人用的：遇到白屏时手动加上即可。
- `--debug-port=` 是给自动化用的：验收、截图、诊断三类运行都开 CDP，一个半秒就死的浏览器会让它们全部因为无关原因失败。绑在 debug port 上而不是 `cfg!(debug_assertions)`，是让 release 构建走 CDP 时行为一致。
- `USAGI_GPU_FALLBACK=0|1` 是环境变量逃生口，用于在开着 debug port 的情况下强制走正常沙箱（本轮诊断就是这么测 A/B/C/E 的）。
- `BASE_FLAGS` 里的 `--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection` **不属于诊断参数**：它们只关掉 Edge 独有的三处浏览器 UI 覆盖层（省略号菜单、PDF 工具条、SmartScreen 页面浮层），在 200×324 无边框面板里没有意义，且不改变任何隔离级别。它们留在默认配置里。

---

## 5. 两种环境下的测试结果

| 环境 | 启动参数 | 结果 |
|---|---|---|
| **正常沙箱环境** | 无参数（双击） | **无法显示**：浏览器进程存活、页面 `url` 为空、无渲染进程、1 份 GPU 崩溃转储。见 `native-ipc-e2e.json` 的 `sandbox` 段——该环境跑不了 35 项 UI 验收，因为页面不加载 |
| **诊断环境** | `--debug-port=<n>`（自动带 `--no-sandbox`） | **全部通过**：35/35 原生 IPC、UI 精修 7/7、面板 49/49、UI 冒烟 13/13、动画 24/24、交互 18/18、角色 31/31 |

为了让「正常沙箱环境」也有一套可执行的数字（而不是只有一句「打不开」），`native-ipc-e2e.mjs` 会在 `USAGI_SANDBOX_PROBE=1`（默认开）时先跑一次不注入 fallback 的启动，记录 `pageLoad` 与 `childProcesses`，再跑正式验收。两者都写进同一个 JSON，`environments` 下分 `diagnostic` 与 `stockSandbox` 两个键。

本轮实际输出（`native-ipc-e2e.json`）：

```text
stock sandbox: NO PAGE  ← the 35 checks below do not describe this configuration
35 pass, 0 fail, 0 not tested
NATIVE_IPC_OK
```

**因此：35/35 是在诊断环境下取得的，正常沙箱环境下同一批用例无法执行。这一点在报告里必须分开标注，不能合成一个「全绿」。**

### 5.1 正常沙箱环境下「能做什么、不能做什么」

| 能力 | 正常沙箱 | 诊断环境 |
|---|---|---|
| 页面渲染 | ❌ 白屏 | ✅ |
| 35 项原生 IPC 验收 | ❌ 无法执行 | ✅ 35/35 |
| 8 张 UI 截图 / UI 联动 7 项 | ❌ | ✅ 7/7 |
| 进程存活、端口监听 | ✅ | ✅ |
| Rust 单元 + 持久化测试（不经 WebView2） | ✅ | ✅ |

Rust 侧共 **185** 项（`--lib` 167 + `persistence_regression` 14 + `whitelist_recognition` 4），全部不经过 WebView2，两种环境结果一致。

---

## 6. 这不是「关掉安全软件」

诊断全程未关闭 Windows Defender、未关闭 SmartScreen、未改 UAC、未关闭防火墙、未加信任站点。`--no-sandbox` 是 Chromium 自身的进程隔离级别开关，作用域限于本应用自己的 WebView2 实例，不影响系统安全软件，也不使用户机器上的其它进程失去保护。

代价要说清楚：`--no-sandbox` 让本应用的渲染器与 GPU 子进程不再运行在受限令牌下。对本项目而言风险可控——它只加载随包发布的本地资源（`tauri://localhost`），不加载远程内容，不打开新窗口，不执行用户输入拼出的脚本。但这仍是**比默认配置更弱的隔离**，所以它被做成按需开启而不是默认。

---

## 7. 仍未解决的问题

`--no-sandbox` 是绕过，不是根因修复。真正的根因是：在本机（Windows 11 build 22631 + WebView2 158.0.4370.45 + 非管理员 session 1）上，Chromium 的沙箱化渲染器无法创建。

已经排除的：

- ❌ GPU 驱动（换 `--use-angle=d3d11` / `swiftshader` / `--disable-gpu` 结果一致）
- ❌ GPU 子进程沙箱（`--disable-gpu-sandbox` 无效）
- ❌ GPU 内联（`--in-process-gpu` 无效）
- ❌ 权限提升（全程非管理员，同一结果）
- ❌ 安全软件拦截（未关闭任何安全软件；且若被拦截，应该在事件日志有记录，本轮未观察到）
- ❌ 应用代码（同一 exe、同一资源、同一 profile 逻辑，只换开关）

尚未排查的：

- Windows 的 **AppContainer / 受限令牌策略**。Chromium 沙箱在 Windows 上依赖 job object + 受限令牌 + AppContainer。若组策略或安全软件改写了 AppContainer 的分配，渲染器会创建失败而浏览器进程照常运行——这与观察到的现象完全一致。
- 是否为该 WebView2 版本（158.x）在本 build 上的已知回归。需要另一台同版本机器做对照；本轮只有这一台。

**结论按题目要求保留为阻塞项：正常沙箱模式仍未启动成功，不得标记为已彻底修复。** 等有一台可对照的机器时，应在此文档追加「对照机器结果」一节。

---

## 8. 附带的第二个环境异常：`SessionFlags` 恒为 LOCK

排查「UI 联动 7/7 掉到 5/7」时，发现了一条与 WebView2 同源的环境线索，记录在此以免日后重复排查。

**现象。** `awareness` 快照长期停在 `paused / session_inactive`，`tracker` 因此不累计学习时间，`BreakDue` 与 `OnBreak` 两步都不发生。用真实输入唤醒机器后，`GetLastInputInfo` 的空闲时间从 `58625 ms` 掉到 `578 ms`——**人明明在用**，但 `session` 仍是 `locked`。

**直接读取原始字段**（`.tmp-wts.ps1`，`WTSQuerySessionInformationW(WTS_CURRENT_SESSION, WTSSessionInfoEx)`）：

```text
bytes=232 level=1 reserved=0 sessionId=1 connectState=0 sessionFlags=0
```

- `level=1`：读到的是 `WTSINFOEX_LEVEL1_W`，偏移正确（`Level/Reserved/SessionId/ConnectState/SessionFlags` 逐字段打印，不是按结构体整体解读）。
- `connectState=0`：`WTSActive`，会话是连着的。
- `sessionFlags=0`：恰好等于 `WTS_SESSIONSTATE_LOCK`。

即：**这台机器上 `SessionFlags` 恒报锁定，与实际是否锁屏无关。** 环境里装着两个虚拟显示适配器（GameViewer、OrayIddDriver），且 `SESSIONNAME=Console`，`explorer` 同在 session 1；这类「无物理控制台/被虚拟显示接管」的会话正是会让该标志失真的条件。

**这是产品缺陷，已修。** 只认 `SessionFlags` 会导致在这类机器上**永久暂停**——一个让用户「明明在学却一秒不涨」的故障。修复在 `windows_source.rs`：

```rust
pub fn session_state() -> SessionState {
    match session_state_raw() {
        SessionState::Locked if !looks_locked() => SessionState::Active,
        other => other,
    }
}

const LOCK_OVERRIDE_IDLE_MS: u64 = 120_000;

fn looks_locked() -> bool {
    match read_idle() {
        None => true,                           // 读不到就不推翻 OS 的结论
        Some(idle_ms) => idle_ms >= LOCK_OVERRIDE_IDLE_MS,
    }
}
```

三点设计取舍：

1. **单向修正。** 只对「报告锁定」再复核，「报告解锁」直接采信。两个方向的错误代价不对称：误判为锁定的后果是计时器永久停摆，误判为活动的后果是多记一段无人使用的时间。
2. **阈值取 2 分钟。** 真锁屏后空闲时间会从锁定那一刻起单调上升，2 分钟足够越过「刚点了锁屏按钮」的噪声，又不至于把「回来但还停在锁屏界面」误算成在用。
3. **读不到空闲时间时退回信任 OS**，而不是假活动——保持「无证据时不擅自记账」的原始约定。

**同样的语义缺口也修在了 `ForcedSceneSource` 上。** 该包装器此前只覆盖 `foreground` / `exe` / `fullscreen` / `idle_ms`，`session` 仍取真实值。于是 `--force-scene=study` 在无人值守的机器上会一边把 `idle_ms` 归零、一边让 `session_state()` 依据同一次真实读取判定为锁定，两路信号互相矛盾，`start_round` 之后立刻被 `paused/session_inactive` 打断。补上 `sample.session = SessionState::Active` 后，原生 IPC 从 23/35 回到 **35/35**。

**本节与 WebView2 的关系：** 同一台机器、同一批虚拟显示适配器，能解释为什么这台机器在两个地方都表现得「和常见环境不一样」。但两者不共享根因，修复也相互独立。

---

## Day 6 复核（2026-12-04）

结论先行：**历史阻塞真实存在；重启后不再复现；根因未定位；保留残余风险。** 本轮没有修改任何沙箱开关，
默认配置仍然是正常沙箱（不带 `--no-sandbox`）。

| 运行 | 沙箱 | `--no-sandbox` | 页面 | renderer | GPU | 判定 |
|---|---|---|---|---|---|---|
| 5× 环境变量 CDP 启动 | 正常 | 否 | 加载 | 1 | 1 | PASS |
| 3× 应用 `--debug-port` 启动 | 正常 | 否 | 加载 | 1 | 1 | PASS |
| 3× 完全裸启动（无 CDP） | 正常 | 否 | 加载 | 1 | 1 | PASS |
| Debug 构建（复测） | 正常 | 否 | `乌萨奇已就绪`，canvas 525×850 | 1 | 1 | PASS |
| Release 构建（复测） | 正常 | 否 | `乌萨奇已就绪`，canvas 525×850 | 1 | 1 | PASS |

合计 11/11 次正常沙箱启动成功；Day 6 代码完成后 Debug/Release 复测仍为 `noSandbox=false`。
证据：`tests/artifacts/v04-day6/stock-sandbox-page.json`、`stock-debug-page.png`、`stock-release-page.png`、
`stock-bare-1/2/3.png`，调查记录见 `tests/artifacts/v04-day6/research-webview2.md`。

### 时间线证据

- 2026-12-01 15:45:22 — 系统日志 `nvlddmkm` 停止响应并恢复（事件 4101，TDR）。
- 2026-12-03 20:45:38 — 应用日志 `msedgewebview2.exe 158.0.4370.45`，故障模块 `msedge.dll`，`0xc0000005`。
- 每次启动 — `Kernel-PnP 219`：`ROOT\DISPLAY\0000/0001`（GameViewer、OrayIddDriver）的 `WUDFRd` 加载失败。
- 2026-12-03 22:15 关机，2026-12-04 08:52 重启 — 之后不再复现。

WebView2 / Edge 运行时版本始终是 `158.0.4370.45`，应用 flags 也没有变化。所有证据指向**会话内的瞬时 GPU 栈故障**
（Crashpad 的 `GPU process isn't usable. Goodbye.` 是症状，不是配置错误），而不是沙箱策略或应用代码缺陷。

### 对产品的处理

1. 保持默认正常沙箱；禁止把 `--no-sandbox` 设为默认。
2. 保留显式 `--gpu-fallback`，只用于人工诊断；诊断模式成功不得记为生产通过。
3. 单实例保护在创建 WebView2 之前生效：`taskkill` 后立即重开曾出现一次
   `failed to create webview: 0x80004005`，干净间隔重试 3/3 成功；这归因于旧实例尚未完全退出的启动竞态，
   已由互斥量 + 启动隔离覆盖。
4. 未加入「静默降级沙箱」或启动 watchdog：任何自动降级都会掩盖真正的回归，本轮不做。

### 残余风险

发布前仍应在目标机器上做一次冷启动验收：正常沙箱、Debug 与 Release 各启动一次，以**页面加载**为准。
如果再次出现「浏览器进程存活、无 renderer、`url: ""`」，按 Day 4.1 的流程采集 Crashpad 与事件日志，
不要用 `--no-sandbox` 掩盖。

---

## Day 7 复核（2026-12-04）

结论不变：**正常沙箱可用；根因未定位；不把诊断模式当生产通过。** Day 7 没有修改任何
WebView2 沙箱开关，Release 默认仍是正常沙箱。

### 实测

`tests/webview2-day7-stock.mjs` 以 `USAGI_GPU_FALLBACK=0`、不带 `--gpu-fallback`、
不带 `--no-sandbox` 启动，并同时要求非空 URL、页面文本、renderer 与 GPU 子进程：

| 构建 | URL | 页面 | Canvas | Renderer | GPU | `noSandbox` |
|---|---|---|---|---|---|---|
| Debug | `http://127.0.0.1:1420/` | 乌萨奇已就绪 · 点击互动 | 525×850 | 1 | 1 | false |
| Release | `http://tauri.localhost/` | 乌萨奇已就绪 · 点击互动 | 525×850 | 1 | 1 | false |

像素抽样（CDP 截图 alpha）：透明角 `(0,0,0,2)`，角色中心约 `(233,216,169,255)`，
说明透明窗口与真实渲染都存在，不是 `about:blank` 假 PASS。

安装版（无任何参数）首次启动同样为正常沙箱：进程树 `noSandbox=false`，窗口 250×405
（200×324 逻辑 @125%），URL `http://tauri.localhost/`。

### 50 分钟连续运行

Day 7.2 的 45 分钟专注 + 5 分钟休息使用**正常沙箱**（无 `--gpu-fallback`、无
`--no-sandbox`）跑完：CDP 在 +10、+30、+40、+45 分钟均能读到页面与 `awareness` 快照，
休息结束后自动开始新轮。期间没有出现浏览器进程存活但无 renderer 的历史症状。

### 残余风险

- 历史白屏发生在特定会话（2026-12-03 20:45 前后），本机重启后未再复现；
  仍未定位到可复现的最小条件。
- 本机持续存在两个虚拟显示适配器（GameViewer Virtual Display Adapter、
  OrayIddDriver Device）与 `Kernel-PnP 219`，是当前最可疑的外部变量。
- 发布后首次冷启动仍需按第 7 节流程复核；若复现，采集 Crashpad 与事件日志，
  不得用 `--no-sandbox` 作为默认配置。
