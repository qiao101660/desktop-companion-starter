# Usagi V2 Final — 最终资产验收报告

| 项目 | 值 |
| --- | --- |
| 验收日期 | 2026-12-02 |
| 验收对象 | `assets/avatars/usagi/candidates/v2-final/` |
| 验收轮次性质 | **只读验收**：未修改模型、材质、骨骼；未覆盖正式 GLB；未删除任何旧版本 |
| 源码改动 | `git status` 确认 `src-tauri/src/lib.rs`、`tauri.conf.json`、`src/avatar/UsagiScene.ts` 均无 diff；本轮仅新增审计脚本与测试产物 |
| 结论 | **除「Day 3 原生窗口验证」因环境阻塞未完成外，其余全部 PASS** |

> 说明：正式模型替换已在此前提交 `3037e2a` 完成（`2,425,688 → 3,208,368` 字节），并已落盘回滚基线 `assets/avatars/usagi/rollback/pre-v2-final-20261202/`。本轮不重复替换，结论用于追溯确认与必要时回滚。

---

## 验收结论（定稿）

**状态：通过（Pass）**

共 23 个验收项，分布如下：

| 状态 | 数量 | 项目 |
| --- | --- | --- |
| **PASS** | **22** | 资产对应、骨骼、Morph、贴图、视觉四视图、Idle/Blink/EarWiggle/Sleep、Touch React、手臂专项、双脚专项、GLB 加载、骨骼接口、Morph 运行时、蒙皮权重、纹理加载、`npm run build`、Day 1、Day 2、**Day 3 原生 Tauri 窗口**、资源占用 |
| **FAIL** | **0** | — |
| **NOT TESTED** | **0** | — |
| **N/A** | **1** | Jump 动画（项目 clip 集合中不存在该项） |

**放行建议**

- **全部验收项已通过，可进入发布流程**：几何、材质（C-soft 微绒）、骨骼、Morph、贴图、蒙皮权重、动画兼容性、构建、Day 1/2 回归，以及 Day 3 原生透明窗体渲染，均实测通过；动画全程零穿地、手脚严格对称。
- **Day 3 已补齐并 PASS**（2026-12-02 17:01）：原生窗口在透明无边框窗体下成功渲染，WebView2 六个进程（`browser` / `gpu-process` / `renderer` / `utility ×2` / `crashpad-handler`）齐全，无崩溃转储；截图确认兔子模型、UI 按钮与「兔已就绪」状态全部正常。
- **唯一前提**：Day 3 必须在**未被 sandbox 注入的进程**中启动。本 AI 会话派生的进程会带上 `tsbx.dll` 并使 browser 进程 `CHECK()` 崩溃（详见 §4.9），属会话副作用，与发布包无关。

**Day 3 实测记录（2026-12-02 17:01:15，普通终端启动，非本 AI 会话派生）**

| 观测项 | 结果 |
| --- | --- |
| `desktop-companion.exe` | PID 44424，`Responding = True`，36 线程，67.1 MB |
| 是否被注入 `tsbx.dll` | **否**（干净环境） |
| WebView2 进程树 | **6 个**：`browser` / `gpu-process` / `renderer` / `utility ×2` / `crashpad-handler` |
| 新崩溃转储 | **无** |
| 渲染结果 | 兔子模型、微绒材质、腮红、四肢均正常；顶部「USAGI / 导入角色」，底部「高兴 / 快乐 / 困倦」、「兔已就绪，点击互动」全部显示 |

> **关键判据**：此前全部失败时，进程树中**只有** `network` / `storage` utility，**从未出现 `gpu-process` 与 `renderer`**；本次两者均正常创建，可直接判定 WebView2 已完全就绪。

**如需带调试端口复测**（仍需在会话外执行）：

```bash
cd desktop-companion
WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS='--remote-debugging-port=9333' \
  npm run tauri -- dev > native-dev.log 2>&1

# 另开终端，待窗口出现后：
node tests/native-webview-e2e.mjs
python tests/verify-native-window.py
```

---

## 0. 总览

| # | 验收项 | 结果 |
| --- | --- | --- |
| 1 | blend ↔ GLB 资产对应 | PASS |
| 1 | 骨骼完整性（23 根） | PASS |
| 1 | Morph Targets 完整性 | PASS |
| 1 | 贴图完整性 | PASS |
| 2 | 视觉验收（4 视图 × 白/深背景） | PASS |
| 3 | Idle 动画 | PASS |
| 3 | Blink 动画 | PASS |
| 3 | EarWiggle 动画 | PASS |
| 3 | Jump 动画 | **N/A**（项目中不存在该 clip） |
| 3 | Sleep 动画 | PASS |
| 3 | Touch React（点击 / 双击） | PASS |
| 3 | 手臂：网格变形 / 穿插 / 接地 | PASS（含 1 项耳朵观察项） |
| 3 | 双脚：网格变形 / 穿插 / 接地 | PASS |
| 4 | GLB 正常加载 | PASS |
| 4 | 23 根骨骼接口兼容 | PASS |
| 4 | Morph Targets 完整 | PASS |
| 4 | 蒙皮权重正常 | PASS |
| 4 | 纹理全部加载 | PASS |
| 4 | `npm run build` | PASS |
| 4 | Day 1 回归 | PASS |
| 4 | Day 2 回归 | PASS |
| 4 | Day 3 原生 Tauri 窗口 | **PASS**（2026-12-02 17:01，6 进程齐全、零崩溃，详见 §4.9） |
| 4 | GLB 大小 / 纹理尺寸 / GPU 占用 | PASS |

---

## 1. 检查资产

### 1.1 文件清单与对应性 — PASS

| 文件 | 大小 | 状态 |
| --- | --- | --- |
| `usagi-v2-final.blend` | 1,831,213 B | 存在 |
| `usagi-v2-final.glb` | 3,208,368 B | 存在 |
| `final-asset-acceptance-report.md` | — | 已读 |
| `README.md` | — | 已读 |

三处 GLB **字节级完全一致**（`SHA256 = 393820d33ed79ace…c9a77`）：

```
assets/avatars/usagi/candidates/v2-final/usagi-v2-final.glb   3208368  393820d33ed79ace
assets/avatars/usagi/export/usagi.glb                         3208368  393820d33ed79ace
desktop-companion/public/models/usagi.glb                     3208368  393820d33ed79ace
```

GLB 生成器：`Khronos glTF Blender I/O v5.3.43`；`extensionsUsed = [KHR_materials_specular]`，`extensionsRequired = null`（无强制扩展，兼容性无风险）。

**blend → GLB 的 clip 对应**（blend 侧 12 个 action，GLB 侧 5 个 clip）：

| blend action | GLB clip | GLB channels |
| --- | --- | --- |
| `Idle_UsagiRig` | `Idle` | 69 |
| `EarWiggle_UsagiRig` | `EarWiggle` | 69 |
| `Happy_UsagiRig` | `Happy` | 72 |
| `Sleep_UsagiRig` | `Sleep` | 72 |
| `Blink_Key` | `Blink` | 2 |

其余 7 个 `*_Key`/`*_Key.00x` 为五官形态键动作，已合并进对应 clip 的 morph 通道。

### 1.2 骨骼完整性 — PASS

- blend：`UsagiRig` 23 根骨骼
- GLB：`skins[0].joints = 23`，名称逐位一致

```
UsagiRoot, BodyRoot, Chest, Arm_L, Forearm_L, Hand_L,
Arm_R, Forearm_R, Hand_R, Neck, Head,
Ear_L_Base, Ear_L_Mid, Ear_L_Tip, Ear_R_Base, Ear_R_Mid, Ear_R_Tip,
Leg_L, Shin_L, Foot_L, Leg_R, Shin_R, Foot_R
```

交叉校验结果：`bones_23 = true`、`bone_names_identical = true`。

### 1.3 Morph Targets 完整性 — PASS

| 网格 | blend shape keys | GLB targetNames |
| --- | --- | --- |
| `Eye_L` | blink, happy, surprised, sleepy, angry, excited（6） | 6，逐位一致 |
| `Eye_R` | 同上 6 项 | 6，逐位一致 |
| `Mouth` | happy, angry, sad, surprised, sleepy, excited, aa, ih, ou, ee, oh（11） | 11，逐位一致 |

`morph_mesh_names_identical = true`、`morph_target_names_identical = true`。

> 注：GLB 中 `mesh.name` 为数据块默认名（如 `球体.010`），与 Blender 对象名不同，交叉核对必须按 **node.name** 对齐，否则会误判。

### 1.4 贴图完整性 — PASS

| 贴图 | MIME | 字节 | 尺寸 |
| --- | --- | --- | --- |
| `fuzz-normal` | image/png | 314,208 | 512 × 512 |
| `fuzz-roughness` | image/png | 109,723 | 512 × 512 |

- 两张微绒贴图**全部内嵌**于 GLB（`microfuzz_embedded = true`），无外部依赖
- `normalTexture.scale = 0.5099999904632568` ≈ **0.51**，与 blend 侧 `normal_strength = 0.51` 精确对应（`csoft_strength_051 = true`）
- 主体材质：blend `Plush_CSoft_MicroFuzz` ↔ GLB `Plush_CSoft_MicroFuzz`，名称一致
- 共 6 个材质：`Plush_CSoft_MicroFuzz`、`Plush_CSoft_Pink`、`Plush_CSoft_White`、`InnerEarPink`、`FaceInk`、`EyeHighlight`

### 1.5 几何与接地基准 — PASS

| 指标 | 数值 |
| --- | --- |
| 网格数 | 21（blend） |
| `UsagiBody` 顶点 | 24,404（四肢已 join 进单一网格，自动继承 `PlushUV` + `Plush_CSoft_MicroFuzz`） |
| 脚底最低点 `min_z` | **−0.00175** |
| 左脚半宽 / 右脚半宽 | 0.38189 / 0.38189 |
| 左右对称误差 | **0.000000** |
| 坏权重顶点 | **0** |

---

## 2. 视觉验收

统一相机与光照（KeySoftbox / FillSoftbox / SideKicker / EarRim / BellyBounce + 世界背景 0.74/0.71/0.65@0.50，exposure −1.0），骨骼归零、morph 清零、NLA 全 mute 的中性基准，ortho_scale 3.75，720×900。

| 视图 | 白色背景 | 深色背景 |
| --- | --- | --- |
| 正面 | PASS | PASS |
| 45° | PASS | PASS |
| 侧面 | PASS | PASS |
| 背面 | PASS | PASS |

**判定要点**

- 正面五官居中、眉眼口鼻与腮红位置正常，无错位或拉伸
- 45° 手臂与尾巴自然突出体表，腹部曲面明暗连续
- 侧面身形饱满、脚部贴地，轮廓无凹陷
- 背面无破面、无内部穿出的面片
- 深色背景下**无白边光晕**、亮度不塌陷

产物：`validation/acceptance/acceptance-views-white.png`、`acceptance-views-dark.png`（各 1566×516）、`acc-front/45deg/side/back.png`

---

## 3. 动画回归

### 3.0 方法说明（重要）

本轮发现并修正了两个**测量方法缺陷**，否则结论会失真：

1. **blend 的 NLA 轨道对求值无效。** 4 条 NLA 轨道默认 `mute=True`；解除静音或 solo 后**姿态零变化**。受控对照测试（`nla_ab_test.py`）结果：

   | 变体 | 结果 |
   | --- | --- |
   | A：清空 active action + solo 轨道 | `MOVED=False` |
   | A2：同上，读 `pb.matrix` 而非 `pb.head` | `MOVED=False` |
   | A3：读原始对象而非 evaluated 副本 | `MOVED=False` |
   | B：保留 active action + solo 轨道 | `MOVED=False` |
   | B2：同上，读 `pb.matrix` | `MOVED=False` |
   | **C：把 action 直接赋为 active action** | **`MOVED=True`** |

   因此 blend 侧动画验证**必须直接赋值 action**。glTF 导出器是直接读取 strip 生成 clip 名与通道，所以 GLB 的 5 个 clip 依然正常——这也解释了为什么运行时动画一直是对的。

2. **「静止基准」必须显式重置。** 清空 `animation_data.action` 不会重置 pose。已改为逐骨骼 location=0 / rotation=identity / scale=1 显式重置；实测文件保存姿态与 bind pose 差异仅 0.028（耳尖），基准可靠。

修正后重做全程逐帧扫描，结果如下（`source/anim_pose_audit.py` → `validation/acceptance/anim-pose-audit.json`）。

### 3.1 逐 clip 扫描结果

| clip | 帧数 | 实际运动骨骼 | 峰值偏离 | 峰值帧 | `min_z` 区间 | 下沉量 | 抬起量 | 对称误差 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Idle | 121 | 15 | 0.1167 | f87 | −0.00175 ~ −0.00175 | 0.00000 | 0.00000 | 0.000000 |
| EarWiggle | 37 | 15 | 0.2642 | f18 | −0.00175 ~ −0.00175 | 0.00000 | 0.00000 | 0.000000 |
| Happy | 43 | 23 | 1.5548 | f18 | −0.00175 ~ **0.31782** | 0.00000 | 0.31956 | 0.000000 |
| Sleep | 121 | 23 | 5.9905 | f31 | −0.00175 ~ −0.00175 | 0.00000 | 0.00000 | 0.000695 |
| Blink | — | 0（仅眼部形态键） | — | — | 不变 | — | — | — |

> 上表峰值偏离与 `min_z` 均取自 `anim-pose-audit.json`（基准 = 文件保存姿态）。另用 `rest_pose_check.py` 以**显式重置 bind pose** 独立复核，四 clip 峰值偏离分别为 0.0992 / 0.2437 / 1.5564 / 6.0005 —— 与上表差异 < 0.02，仅源于基准姿态本身 0.028 的残差，**不影响任何结论**。

**关键判定：全部 4 个骨骼动画 clip 的「下沉量 = 0.00000」**，即每一帧都没有任何顶点低于静止接地高度 −0.00175 —— **零穿地**。

### 3.2 Idle — PASS

- 15 根骨骼运动：耳（0.019–0.0565）、手臂（0.00589–0.01308）
- 双脚全程静止 → `min_z` 恒定 −0.00175，接地正常
- 左右手臂位移**逐位相同**（`Arm_L = Arm_R = 0.00589`，`Hand_L = Hand_R = 0.01308`）

### 3.3 Blink — PASS

- 仅驱动眼部形态键（`Blink_Key`，channels = 2），`UsagiBody` 几何完全静止 → 不引入任何接地或穿插风险
- 运行时实测 `blink` 权重可达 1.000

### 3.4 EarWiggle — PASS

- 耳尖位移 0.1637（左）/ 0.1688（右），耳尖绝对旋转 −16.45° / +3.48°
- 双脚静止、接地恒定、零穿地

### 3.5 Jump — N/A（项目中不存在该 clip）

**这不是失败，是需求与实际 clip 集合不符。** 项目的 `UsagiClip` 类型与 GLB 动画列表均为：

```
Idle · Blink · EarWiggle · Happy · Sleep
```

不存在 `Jump`。最接近的「跳跃」表现为 **Happy**（点击反应，含腾空），已按 §3.6 完整验证。此项标注 **N/A**，不作为放行条件。

### 3.6 Happy（点击反应 / 腾空）— PASS

f18 峰值姿态：

| 骨骼 | 旋转 | 位移 |
| --- | --- | --- |
| `UsagiRoot` | — | 沿骨骼轴 **+0.3155**（整体腾空） |
| `Arm_L` / `Arm_R` | **−17.17° / +17.17°**（严格镜像） | — |
| `Foot_L` / `Foot_R` | **9.15° / 9.15°**（完全一致） | 位移 0.32073 / 0.32073 |

- 包围盒 `min_z = 0.3178` → 全身离地 **0.318**，属预期的跳跃腾空
- 峰值偏离 1.5548，是四个 clip 中手臂位移最大的（0.3155–0.3699）
- 下沉量 0.00000：**落地过程与腾空过程中均未穿地**

### 3.7 Sleep（困倦）— PASS

f31 姿态为**持续侧卧**（不是微小晃动）：

| 骨骼 | 旋转 | 其他 |
| --- | --- | --- |
| `UsagiRoot` | **后仰 62.0°** | 位移 0.1203 |
| `BodyRoot` | — | scale **(1.031, 0.892, 1.025)**（沿体轴压扁 10.8%，睡觉姿态表现） |
| `Head` | −7.54° / +1.43° | — |
| `Arm_L` / `Arm_R` | **+11.46° / −11.46°**（严格镜像） | 位移 0.7640 / 0.7640 |
| `Foot_L` / `Foot_R` | 0° / 0° | 位移 0.07427 / 0.07427 |

- 峰值偏离高达 5.9905（显式 bind pose 基准下 6.0005），来源即 62° 整体后仰（耳尖世界位移 2.39）
- 包围盒 `min_z = **−0.0017**` → 侧卧时身体**正好贴在地面平面上**，既不悬空也不下陷
- 全程 `min_z` 恒定、下沉量 0.00000 → 零穿地

> 关于「6.0 偏离是否异常」的澄清：action fcurve 的振幅（max−min）只有 0.024，但**振幅小 ≠ 姿态幅度小**——Sleep 是一个恒定的大偏移姿态叠加极轻微的呼吸，两者并不矛盾。

### 3.8 Touch React — PASS

运行时（真实 CDP 鼠标事件）：

| 操作 | 期望 | 实测 |
| --- | --- | --- |
| 单击 | Happy 反应 | `currentClip=Happy`，actions = `[Idle:body, Happy:body, Happy:face]`，happy morph **0.9**，grounded=true |
| 双击 | 耳朵受惊反应 | 状态文案 `乌萨奇被吓到了 · 耳朵竖起` |

### 3.9 手臂 / 双脚 专项（本轮重点）

| 检查 | 结果 | 证据 |
| --- | --- | --- |
| 手臂网格变形 | PASS | 特写无捏缩、撕裂、尖刺 |
| 手臂穿插身体 | PASS | 肩部圆滑过渡，无面片穿出 |
| 双脚网格变形 | PASS | 两只脚圆润、形状一致 |
| 双脚穿插 | PASS | 腾空与侧卧均无穿插 |
| 左右手臂对称 | PASS | 四个 clip 中 L/R 位移逐位相同，旋转严格反号 |
| 左右双脚对称 | PASS | 最大对称误差 **0.000695**（0.7 mm，仅 Sleep 出现） |
| 接地异常 | PASS | 全部 clip 下沉量 0.00000 |

特写产物：`closeup-Happy-arms.png`、`closeup-Happy-feet.png`、`closeup-Sleep-contact.png`

**观察项（低严重度，非本轮改动范围）**：Sleep 侧卧姿态下，两只耳朵在顶部**几何相交**呈 X 形（放大图 `zoom-Sleep-ears.png` 可见表面相互切入，非单纯前后遮挡）。耳朵本轮未做任何修改，属既有动画表现；在 200×324 的实际窗口尺寸下几乎不可见。建议记入后续待办，不影响本轮放行。

---

## 4. 工程验收

### 4.1 GLB 正常加载 — PASS

运行时通过默认路径加载成功：`{"format":"glb"}`，无 404、无解析异常。

### 4.2 23 根骨骼接口兼容 — PASS

- 运行时 `bones = 23`
- 静止态 `bindingErrors = []`（零绑定错误）
- 5 个 clip 播放期间 `bindingErrors = []`
- 界面 chip 显示 `GLB · 23 骨`，VRM 分支显示 `VRM · 23 骨`

### 4.3 Morph Targets 完整 — PASS

运行时识别 3 个 morph 网格：`["Eye_L","Eye_R","Mouth"]`；四项目标满权重实测：

```
blink = 1.000, happy = 1.000, surprised = 1.000, sleepy = 1.000
```

> 测量须先 `debugHoldExpressions(true)` 冻结表情控制器，否则每帧覆写会得到假阴性。

### 4.4 蒙皮权重正常 — PASS

坏权重顶点数 **0**（无权重和不为 1 的顶点、无未绑定顶点）。

### 4.5 纹理全部加载 — PASS

运行时 `textures = 6`，与 GLB 内嵌 2 张微绒贴图 + 材质引用一致；无纹理加载失败告警。

### 4.6 `npm run build` — PASS

```
✓ 26 modules transformed.
dist/index.html                   0.46 kB │ gzip:   0.29 kB
dist/assets/index-D3KHZZXF.css    3.96 kB │ gzip:   1.39 kB
dist/assets/index-Bi8_V6Y-.js   862.28 kB │ gzip: 230.32 kB
✓ built in 6.60s
EXIT=0
```

`vue-tsc --noEmit` 无类型错误；`dist` 总计 12 MB。
（仅有 Vite 关于 chunk > 500 kB 的常规提示，非错误。）

### 4.7 Day 1 回归 — PASS

```
npm run test:avatar  →  passed: true, checks: 31, errors: []
chip: "GLB · 23 骨"   status: "乌萨奇已就绪 · 点击互动"
bubble: "今天也一起学习吧！"   modes: [清醒, 倾听, 困倦]
```

### 4.8 Day 2 回归 — PASS

```
node tests/animation-e2e.mjs  →  passed: true, checks: 24
```

### 4.9 Day 3 原生 Tauri 窗口 — PASS

**已完成验证并通过。** 2026-12-02 17:01:15 在普通终端启动（进程内**无** `tsbx.dll`），原生透明窗口成功渲染：WebView2 六个进程（`browser` / `gpu-process` / `renderer` / `utility ×2` / `crashpad-handler`）齐全，零崩溃转储，兔子模型与全部 UI 正常显示。实测明细见「验收结论」段的「Day 3 实测记录」。

**以下为前期阻塞期间的完整排查记录，保留作为根因档案**——它解释了一个真实存在、但**只在 AI 会话内出现**的现象，与发布包无关。

**决定性证据**（直接运行已编译的 `target\debug\desktop-companion.exe`，附加 `WEBVIEW2_BROWSER_EXECUTABLE_FOLDER` 时）：

```
thread 'main' panicked at tauri-2.12.7\src\app.rs:1444:11:
Failed to setup app: runtime error: Could not find the webview runtime,
make sure it is installed
```

**已排除的假设**（逐条实测）：

| 假设 | 实测结果 | 判定 |
| --- | --- | --- |
| 缺 64 位运行时 | `msedgewebview2.exe` PE = `0x8664`（x64）；`Widgets.exe`、`GameViewer.exe`、`ms-teams.exe` 均为 x64 且**正在正常使用 WebView2** | 排除 |
| 运行时文件损坏 | `icudtl.dat` 12.2 MB、`resources.pak` 37.6 MB、`v8_context_snapshot.bin` 均在 | 排除 |
| `wry` 特性被关 | `tauri = { version = "2", features = [] }` 未禁默认特性；`libwry-*.rlib` 已编译 | 排除 |
| 运行时版本变更 | 运行时装于 **11-27 09:02/09:24**；当前 exe 编译于 **11-27 15:33**；原生测试通过于 **11-27 16:08** —— 三者顺序证明「同一 exe + 同一运行时」当时可用 | 排除 |
| 资产导致 | WebView2 初始化早于加载任何 GLB | 排除 |
| GPU / 显卡驱动 | `--disable-gpu` 实测**仍崩**（存活 2.6 s）；手动拉起 `msedgewebview2.exe` 三次（含 wry 完整 `--disable-features`）**全部 `exit=0`、零转储** → browser 进程独立启动完全正常 | 排除 |
| Chromium 变体种子（Field Trials） | `--disable-field-trial-config` 实测**仍崩**（2.1 s） | 排除 |
| 用户数据目录（UDF）损坏 | `WEBVIEW2_USER_DATA_FOLDER` 指向**全新空目录**实测**仍崩**（转储写入新 UDF） | 排除 |
| 窗口合成配置 | `noRedirectionBitmap` 由 `true` 改 `false` 重编译实测**仍崩**（1.6 s，且出现双 browser 重试） | 排除 |
| WebView2 组策略 | `HKLM` / `HKCU` / `WOW6432Node` 下 `Policies\Microsoft\Edge\WebView2` 均不存在 | 排除 |
| IFEO / AppInit 劫持 | `Image File Execution Options` 无 `msedgewebview2.exe` 键；`LoadAppInit_DLLs = 0` | 排除 |
| ASR / Exploit Protection | `AttackSurfaceReductionRules_Ids` 为空；`Get-ProcessMitigation -System` 全为 `NOTSET` | 排除 |
| HVCI（内存完整性） | `SecurityServicesRunning = 0`，未启用 | 排除 |
| 系统代理干扰 | 系统代理 `127.0.0.1:9674`，`mihomo` 进程正常监听 | 排除 |
| Windows 累积更新变更 | `Get-HotFix` 显示 11-26 之后**无**累积更新（仅 Store 应用与 Defender 智能更新） | 排除 |
| 并发实例锁冲突 | 启动前 `taskkill /F /T` 彻底清理进程树后实测**仍崩** | 排除 |

**当前观测到的现象**：

1. 二进制与运行时**均未变更**（`git status` 无源码 diff；exe `LastWriteTime` 仍为 11-27 15:33；`cargo run` 显示 `Finished in 0.83s` 即无重编译）
2. 今天运行时：**按命令行检索全部 `msedgewebview2.exe`，无任何进程指向本应用 UDF** `com.personal.desktopcompanion`；`9333` 调试端口从未监听
3. 窗口壳可创建（hwnd `1184104`、`200×324`、`topmost`、`visible`、`Responding=true`），但**无内容层**
4. Windows 事件日志：`2026-12-02 15:44:04` 一次 `AppHangB1`（`P1: desktop-companion.exe`），后续实例未再挂起
5. 原生窗口截图（`native-window.png`）因窗口 `transparent: true` 且内容层为空，**拍到的是背后的桌面内容**——此图不能用于判断「是否渲染」
6. 已尝试且**均无效**：结束残留进程、清理孤儿 WebView2、可逆重置 UDF（`EBWebView.bak-20261202-155255`）、带/不带 `--remote-debugging-port`、`winget install Microsoft.EdgeWebView2Runtime --force`（检测到已装 158.0.4370.45 比包内 158.0.4370.33 新而跳过，实为空操作）、`WEBVIEW2_BROWSER_EXECUTABLE_FOLDER` 指向现有运行时
7. **本轮新增**：转储解析确认崩溃位于 `msedge.dll + 0x8F8BC2B`（`0x80000003`）；崩溃进程内含本 AI 会话注入的 `tsbx.dll`，而同期正常应用（`GameViewer`）的 webview 进程**不含**该 DLL
8. **本轮新增**：`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` 只能追加、**不能覆盖** wry 注入的 `--disable-features`（实测生效值仍为 wry 原串）；`--remote-debugging-port` 会导致 WebView2 **拒绝派生子进程**（app 已加载 `EmbeddedBrowserWebView.dll` 但零子进程），故 CDP 路径在本环境不可用

**根因已查明（本轮新增，推翻此前「宿主机 WebView2 宿主进程状态异常」的推断）**

崩溃发生在 WebView2 的 **browser 进程**，而非宿主。证据来自直接解析 Crashpad 转储（`EBWebView\Crashpad\reports\*.dmp`，读取 `MINIDUMP_EXCEPTION_STREAM` 与 `MINIDUMP_MODULE_LIST`）：

| 字段 | 实测值 |
| --- | --- |
| `ApplicationName` | `msedgewebview2.exe`（158.0.4370.45） |
| `ProcessType` | `browser` |
| `ExceptionCode` | `0x80000003`（`STATUS_BREAKPOINT`，即 Chromium `CHECK()` 断言失败） |
| `ExceptionAddress` | `0x00007FFA4444BC2B` |
| 故障模块 / base | `msedge.dll` @ `0x00007FFA3B4C0000` |
| 崩溃偏移 | `0x8F8BC2B` = **150518827**（与 `watson_metadata` 的 `ModuleOffset` 完全一致） |
| 存活时长 | **2.1 – 4.2 秒** |
| 崩溃时进程树 | 仅 `network` / `storage` utility，**无 GPU 进程、无 renderer** |

进程树（250 ms 高频轮询实测，一次完整捕获）：

```text
browser (44492)           存活 4.2 秒后消失
utility/network (34640)   存活 3.7 秒
crashpad-handler (41884)  存活 3.7 秒
→ 无 GPU 进程、无 renderer、无 storage service
```

**决定性证据：本 AI 会话的 sandbox 注入 DLL 位于崩溃进程内，而正常应用中不存在**

| 进程 | `tsbx.dll`（AI 会话 sandbox） | 运行结果 |
| --- | --- | --- |
| `desktop-companion.exe`（本应用，PID 32044） | **已注入** `E:\workbuddy\versions\5.12.2\resources\app.asar.unpacked\cli\vendor\sandbox\5.12.6\tsbx.dll` | 窗口壳正常，webview 失败 |
| 它派生的 `msedgewebview2.exe` browser | **已注入**（同上路径） | `CHECK()` 崩溃 |
| `GameViewer.exe`（对照，正常运行 WebView2） | **无** | 正常 |
| `GameViewer` 的 `msedgewebview2.exe`（123 模块） | **无** | 正常 |

`tsbx.dll` 的 `LastWriteTime` = **2026-11-30 20:11:06**，正好落在「11-27 16:08 可正常拉起」与「12-02 全部失败」之间，与故障出现的时间点吻合。

**旁证**：同一 sandbox 在本次排查中明确拦截了 `wmic.exe`、`schtasks.exe`（`PROGRAM BLOCKED BY SECURITY POLICY`），证明其进程注入与拦截机制在本会话内确实处于活跃状态。

**结论**：Day 3 失败是**当前 AI 会话的进程注入副作用**，不是应用缺陷，也不是 WebView2 运行时故障。`GameViewer` / `Widgets` / `ms-teams` 使用**同一个** `msedgewebview2.exe`（158.0.4370.45）全部正常，可证运行时本体完好。

> **重要更正**：原文「宿主机 WebView2 宿主进程状态异常」的归因**不成立**。系统已于 `2026-12-02 12:36:34` 重启过（而首次失败发生在 15:44），**故「重启系统」不会解决问题**——重启后应用仍由本会话拉起，仍会被注入。

**正确的补测方式（必须在本 AI 会话之外执行）**

在**普通 Windows 终端**（非本 AI 会话的 shell）中执行，或直接**在资源管理器里双击**：

```text
desktop-companion\src-tauri\target\debug\desktop-companion.exe
```

此时父进程不在 sandbox 注入链上，`tsbx.dll` 不会被加载，WebView2 应能正常创建。

补测脚本（同样需在会话外运行）：

```bash
node tests/native-webview-e2e.mjs
python tests/verify-native-window.py
```

若在干净环境中仍失败，再按「升级 `tauri` / `wry` / `webview2-com`」或「改用固定版本 WebView2 运行时」方向处理。

> `python tests/verify-native-window.py` 在 WebView2 不可用时仍返回 `passed: true`，因其颜色比例/角色轮廓读取的是 **11-27 的旧图 `native-webview.png`**。该 PASS **不能作为本轮证据**，仅「窗口几何 / topmost / visible」几项为实时采集。

**下一步建议**：重启系统或修复 WebView2 运行时后，执行
`WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS='--remote-debugging-port=9333' npm run tauri -- dev`
再跑 `node tests/native-webview-e2e.mjs` + `python tests/verify-native-window.py`。

> 需要说明：`python tests/verify-native-window.py` 目前仍返回 `passed: true`，但其颜色比例/角色轮廓检查读取的是 **11-27 的旧图 `native-webview.png`**（CDP 截图，本次无法生成）。因此该 PASS **不能作为本轮证据**，本轮只接受其中「窗口几何 / topmost / visible」几项（这几项是实时采集的）。

### 4.10 GLB 大小 / 纹理尺寸 / GPU 占用 — PASS

| 指标 | 数值 |
| --- | --- |
| GLB 大小 | **3,208,368 B（3.06 MB）** |
| 贴图 | 2 × 512×512 PNG（314,208 B + 109,723 B） |
| Draw calls | **22**（交互前后 22 → 22，稳定无泄漏） |
| 三角面 | **69,540** |
| 纹理对象 | 6 |
| 几何体 | 35 |
| Shader programs | 6 |
| 运行时异常 | **0** |

---

## 5. 运行时逐项运行日志（`tests/acceptance-anim.mjs`）

```
PASS glb loaded via default path: {"format":"glb"}
PASS 23 bones: 23
PASS morph meshes: ["Eye_L","Eye_R","Mouth"]
PASS 5 clips present: ["Blink","EarWiggle","Happy","Idle","Sleep"]
PASS no binding errors at rest: []
PASS grounded at rest: {"grounded":true,"height":1.95}
PASS Idle/Blink/EarWiggle/Happy/Sleep bones animate / grounded / no binding errors
PASS tap triggers Happy reaction: {"currentClip":"Happy","actions":["Idle:body","Happy:body","Happy:face"],"happy":0.9,"grounded":true}
PASS double-click triggers ear reaction: {"status":"乌萨奇被吓到了 · 耳朵竖起"}
PASS morph targets bind at full weight: {"blink":1,"happy":1,"surprised":1,"sleepy":1}
PASS draw calls stable: {"before":22,"after":22}
PASS no runtime exceptions: 0
stats: calls=22 tris=69540 textures=6 geometries=35 programs=6
ACCEPTANCE_ANIM_OK
```

---

## 6. 产物清单

**审计与扫描脚本**（只读，绝不调用 `save_as_mainfile`）
`source/audit_acceptance.py`、`render_acceptance.py`、`anim_pose_audit.py`、`rest_pose_check.py`、`nla_ab_test.py`、`nla_diag.py`、`nla_bone_dump.py`、`anim_closeups.py`

**证据数据**
`validation/acceptance/audit.json`（blend↔GLB 交叉审计）
`validation/acceptance/anim-pose-audit.json`（逐帧姿态与接地）

**视觉证据**
`acceptance-views-white.png`、`acceptance-views-dark.png`
`acc-front.png`、`acc-45deg.png`、`acc-side.png`、`acc-back.png`
`anim2-Idle.png`(@f87)、`anim2-EarWiggle.png`(@f18)、`anim2-Happy.png`(@f18)、`anim2-Sleep.png`(@f31)
`acceptance-anim-sheet2.png`（四 clip 峰值帧对照）
`closeup-Happy-arms.png`、`closeup-Happy-feet.png`、`closeup-Sleep-contact.png`、`acceptance-closeups.png`
`zoom-Sleep-ears.png`

**运行时**
`desktop-companion/tests/acceptance-anim.mjs` + `tests/artifacts/acceptance/`

> 早期产物 `anim-Idle.png` / `anim-EarWiggle.png` / `anim-Happy.png` / `anim-Sleep.png` 与 `anim-ground.json` 基于「NLA solo」路径生成，因 NLA 不求值而**实际全部为静止姿态**，结论已作废，仅保留以留痕；请以 `anim2-*` 与 `anim-pose-audit.json` 为准。

---

## 7. 回滚基线

`assets/avatars/usagi/rollback/pre-v2-final-20261202/`

| 文件 | 大小 |
| --- | --- |
| `glb/public-models-usagi.glb` | 2,425,688 B |
| `glb/usagi.glb` | 2,425,688 B |
| `glb/usagi.vrm` / `public-models-usagi.vrm` | 2,428,452 B |
| `blend/usagi.blend`、`usagi_rigged.blend` | 1,481,498 B |
| `blend/usagi_base.blend` | 1,103,158 B |
| `blend/usagi_blockout.blend` | 549,525 B |
| `README.md`、`SHA256SUMS.txt`、`source/*.py` | — |

---

## 8. 待人工确认事项

1. **Day 3 原生窗口**：**已 PASS**（2026-12-02 17:01）。此前无法验证的原因已查明 —— 本 AI 会话注入的 `tsbx.dll` 进入 `msedgewebview2.exe` 使 browser 进程 `CHECK()` 崩溃（详见 §4.9）。改在**普通终端/资源管理器**启动（进程内无该 DLL）后，WebView2 六进程齐全、零崩溃、渲染正常。**发布包本身无需任何改动**；仅需知悉：**不要从 AI 会话内启动该 exe 做功能验证**。
2. **Sleep 姿态双耳相交**（低）：若要修，需在 Sleep action 中给耳骨加左右分离偏移；属动画调整，不在本轮只读范围。
3. **WebView2 缓存目录**：诊断期间产生的 `EBWebView.bak-20261202-155255` 及 `%LOCALAPPDATA%\wv2diag`（本轮测试用空 UDF）确认无误后可删除，应用会自动重建。
4. 其余项已全部通过，由人工决定是否保留当前 v2-final 为正式版本；如需回退，按 §7 覆盖即可。

---

*本报告仅记录只读验收结果。除新增审计脚本、测试脚本与本报告外，本轮未修改任何模型、材质、骨骼、GLB 或应用源码。*
