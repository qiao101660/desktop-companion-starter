# Usagi V0.3 — 角色互动系统验收报告

- 日期：2026-12-03
- 分支基线：`master` @ `2046948`（本报告合入的提交）
- 结论：**18/18 交互验收、24/24 动画回归、31/31 角色回归、26/26 产物验收全部通过；0 失败。**

---

## 1. 范围与约束

本轮只做交互，不动模型：

- 不重新建模、不改材质、不改骨骼、不改现有动画 clip 接口
- 不接入 ASR / LLM / TTS
- 复用既有 `UsagiBodyController` / `UsagiEarController` / `AnimationMixer` / Morph Targets

资产身份在本轮前后一致（V0.4 Day 1 复核）：

| 文件 | SHA-256 |
|---|---|
| `public/models/usagi.glb` | `393820d33ed79aceebb374410760fddbf047180bc7d6d3edb5643dce380c9a77` |
| `public/models/usagi.vrm` | `4fbd4a4325351217b192c0e2b5718afd8ad5345091c2933724597f88465d8a48` |

---

## 2. 原生环境确认

截图必须在**用户自己启动的实例**上实时抓取，不得复用历史截图。

本次由 `tests/capture-native-window.py` 从运行中窗口直接抓图：

| 项 | 实测值 |
|---|---|
| 抓取时刻 | 2026-12-02 17:10:14 |
| 窗口句柄 | `hwnd 333784` |
| 物理尺寸 | `250 × 405`（逻辑 200×324 @ 125% 缩放） |
| 抓取方式 | `PrintWindow(PW_RENDERFULLCONTENT)`，`GetDIBits` 负 `biHeight` |
| 产物 | `tests/artifacts/v03/native-window.png`，59362 字节 |
| SHA-256 | `14c291c2fbe97252147149a5da369d6d2f71b07d16da64d7eabed39e1a817810` |
| 不透明像素比 | `1.0` |
| 非黑像素比 | `0.4744` |
| WebView2 进程 | `browser 7500` / `crashpad-handler 18472` / `gpu-process 30304` / `utility 50092` / `utility 31988` / `renderer 46824` |

**关键坑：DPI 感知。** 首轮抓图只拿到 200×324，角色右下角被裁掉，看起来像"脚没了"。真实原因是抓图进程不是 DPI 感知的：125% 缩放下 `GetWindowRect` / `GetWindowDC` 被系统虚拟化，窗口只报到 200×324 并裁掉右下角。调用 `SetProcessDpiAwarenessContext(PER_MONITOR_AWARE_V2)` 后重抓，`nonBlackRatio` 由 0.5887 变为 0.4744，脚部与底栏完整出现。

---

## 3. 十区域命中测试

`src/avatar/UsagiHitRegion.ts`，10 个区域、12 个碰撞代理。

### 3.1 两个设计不变量

1. **先过真实几何，再谈区域。** 射线必须同时命中 `intersectObject(this.model, true)`，否则一律返回 `null`。代理只是近似体，网格才是真相；缺这条，空白处的点击也会被某个体积代理接收。
2. **区域按声明优先级判定，不按射线距离。** 代理是体积：脸颊代理整个嵌在头部代理内部，比较距离没有意义。

优先级表（数字小者优先）：

| 优先级 | 区域 | 理由 |
|---|---|---|
| 10 | `LeftCheek` / `RightCheek` | 嵌在头内，必须最优先 |
| 20 | `LeftEar` / `RightEar` | 与头壳重叠 |
| 30 | `LeftArm` / `RightArm` | 贴近身体 |
| 40 | `LeftFoot` / `RightFoot` | 小目标，需压过 Belly |
| 50 | `Head` | 大体积兜底 |
| 60 | `Belly` | 最大兜底 |

### 3.2 代理形状

- `ellipsoid`：锚骨 + offset + radii
- `chain`：沿骨骼链串球，可跟随耳朵/手臂弯曲

实测几何常量（`tests/probe-usagi-landmarks.mjs` 探出）：头壳 y 0.59–1.39、半宽最大 0.68；耳网格 y 1.33–1.90（骨骼只到 1.714，故耳链末端需 `tail` 延长）；腮红 x 0.27–0.51 / y 0.77–0.90 / z≈0.29；手臂 x 0.46–0.61 / y 0.33–0.55；脚 y 0–0.10 / x ±0.25。

**注意**：`UsagiBody` 是 48804 面的合并外壳，头/躯干/四肢全在其中，无法按 Mesh 名判定区域——这正是必须用"独立代理 + 优先级"而不是"网格名查表"的原因。

### 3.3 十区域实测

| 区域 | 形状 | 代理数 | 屏幕中心 |
|---|---|---|---|
| `Head` 头部 | ellipsoid | 1 | (210, 305) |
| `LeftEar` 左耳 | chain | 4 | (230, 145) |
| `RightEar` 右耳 | chain | 4 | (190, 145) |
| `LeftCheek` 左脸颊 | ellipsoid | 1 | (314, 346) |
| `RightCheek` 右脸颊 | ellipsoid | 1 | (106, 346) |
| `Belly` 肚子 | ellipsoid | 1 | (210, 463) |
| `LeftArm` 左手 | chain | 3 | (340, 440) |
| `RightArm` 右手 | chain | 3 | (约 80, 440) |
| `LeftFoot` 左脚 | ellipsoid | 1 | — |
| `RightFoot` 右脚 | ellipsoid | 1 | — |

逐区域中心点击全部回传正确区域，射线同时命中 `UsagiBody` / `Blush_L` / `InnerEar_L` 等真实网格与对应代理。

---

## 4. 九个互动动作

全部复用既有控制器与 Morph Targets，未新增动画资产。

| 动作 | 实现手段 |
|---|---|
| `PetHead` | Happy clip + `happy` 表情 + 头部轻微点头 + squash |
| `TouchLeftEar` | 左耳加法脉冲（见 §4.1） |
| `TouchRightEar` | 右耳加法脉冲，与左耳严格独立 |
| `PokeLeftCheek` | `surprised` 表情 + 头部侧摆 |
| `PokeRightCheek` | 同上，反向 |
| `TouchBelly` | squash + 轻微下压 |
| `DragRelease` | `dragEnd` 后回弹 |
| `DoubleClick` | Happy + 转圈 |
| `Annoyed` | `angry` 表情（本轮新增）+ 摇头 |

### 4.1 耳骨控制权的判定

若导入的 clip 中存在 `Ear_[LR]_*.quaternion` 轨道，则 mixer 每帧覆写耳骨，程序化弹簧不能直接写骨骼——否则结果会被下一帧冲掉。此时施加**加法脉冲**；否则（程序化弹簧拥有耳骨）走 `earState.velocity` 注入。判据见 `setupAnimations` 中的 `earAnimTracked` 探测。

左右独立实测：`earImpulse.L > 0.05 && R == 0` 与其反向同时成立。

---

## 5. 手势识别

`src/avatar/UsagiInteraction.ts`，6 类手势。

| 阈值 | 值 |
|---|---|
| `TAP_MAX_MS` | 320 |
| `TAP_MAX_TRAVEL` | 6 px |
| `HOLD_MS` | 560 |
| `DRAG_MIN_TRAVEL` | 24 px |
| `DRAG_MIN_STRAIGHTNESS` | 0.72 |
| `PET_STROKE_MIN` | 5 px |
| `PET_STROKES_BEFORE_EVENT` | 3 |
| `DOUBLE_TAP_MS` | 260 |

### 5.1 抚摸 vs 拖拽：按路径形状，不按速度

这是本轮最容易做错的地方。按速度判别必然失败——慢速拖窗口会被当成抚摸，快速抚摸会被当成拖拽。

**判别依据是路径形状**：抚摸会反转方向，拖拽不会。

- 水平位移 ≥ 5px 记一次 stroke，累计 ≥ 3 次触发 `pet`
- 直线性 = 净位移 / 路径长度 ≥ 0.72 且直线位移 ≥ 24px 触发 `dragStart`
- 一旦确认抚摸就**锁定**，永不升级为拖拽

`DRAG_MIN_TRAVEL` 取 24px 而非 14px 的理由：必须大于一次抚摸的振幅，否则第一个半程就会在回程揭示反转之前抢先升级成拖拽。

### 5.2 事件丢失的兜底

- `pointerdown` 挂 canvas；`pointermove` / `up` / `cancel` / `blur` 挂 window（拖拽会离开 200px 窄窗）
- `window.blur` → `reset("blur")`，防止 Alt-Tab 后宠物卡在按住姿态
- Windows 原生 `startDragging()` 会吞掉 `pointerup`，所以 `beginWindowDrag()` 返回的 Promise 是唯一可靠的拖拽结束信号；浏览器环境另加 6 秒看门狗

---

## 6. 调试面板

默认隐藏（`document.querySelector('.debug-panel') === null`）。展开后 `.debug-grid` 提供 **9 个控制项**：命中区域可视化开关 + 8 个动作。仅在 `import.meta.env.DEV` 或 `?debug` 下可用。

---

## 7. 验收结果

| 套件 | 结果 |
|---|---|
| `tests/interaction-e2e.mjs` | **18 / 18 通过，0 失败** |
| `tests/acceptance-anim.mjs` | 全部 PASS，`ACCEPTANCE_ANIM_OK`（`calls=22 tris=69540 textures=6`） |
| `tests/animation-e2e.mjs` | `passed: true`，24 项 |
| `tests/avatar-e2e.mjs` | `passed: true`，31 项，`errors: []` |
| `tests/verify-artifacts.py` | `passed: true`，26 / 26 |

---

## 8. 本轮修掉的两个真 bug

### 8.1 `playClip(name, fade = 0)` 不停旧动作

`fade = 0` 时既不 crossFade 也不 `stop()`，导致新旧两个动作权重同为 1、姿态混合残留。实测 `activeActions` 出现 `["Idle:body", "Happy:body"]` 并存。

修复：`else { previous.stop(); }`。

### 8.2 截图落在随机动画相位

两个独立的相位问题，都表现为"验收偶发失败"：

1. **耳朵**：原判定在剪影高度 3% 处找两段奶油色。但两只耳朵是**刻意并拢**的，奶油外轮廓在耳尖本就相接；采样 2%–18% × 三个姿态证明，奶油从 2% 到 5% 之间任意高度都会连成一段。固定在 3% 实际测的是**动画相位**而非几何。
   修复：改用**内耳粉色**判定（每只耳独立的网格，任何相位下都稳定为两段），同时把 `silhouetteRuns` 一并写入报告，融合事实仍然留证。

2. **眼睛**：眨眼由 `elapsed + Math.random()` 驱动，与 mixer 无关，截图必然偶尔落在 150ms 眨眼窗内。更深一层：加载后的开心反应是在"就绪"状态**之后**才触发的，所以"等权重归零"会在反应开始前的空档里立刻通过，随后截图正好抓到 `Eye.happy = 0.9` 的弯眼。
   修复：① 新增 `debugSetAutoBlink()` 在基线截图期间关闭自动眨眼；② 等待逻辑改为先观测到反应出现、再等它结束。

修复后连续三次重跑 `avatar-e2e` + `verify-artifacts` 均为 26/26。

---

## 9. 资产未变更声明

本轮未修改任何模型、材质、骨骼或动画文件。`usagi.glb` / `usagi.vrm` 的 SHA-256 与 V2 Final 一致（见 §1）。
