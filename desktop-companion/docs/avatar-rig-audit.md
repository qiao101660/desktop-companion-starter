# V0.2 / Day 1 — 角色资产与绑定核验（avatar-rig-audit）

- 日期：2026-11-28（Asia/Shanghai）
- 依据：`v0.2plan.md` §4.1 任务 0、§12「现在就开始 / Day 1」
- 分支：`feature/avatar-animation`（基线提交 `chore: V0.2 Day1 baseline`）
- 结论：**绑定真实可用、蒙皮权重正确，可以直接进入动作制作，不需要重建或修绑定。**

本文件只记录实测数据与可复现命令；没有重建项目、没有改造型、没有接入 ASR/LLM/TTS。

---

## 1. 桌面实际加载的是哪个模型

| 环节 | 实际值 |
|---|---|
| 加载代码 | `src/components/AvatarStage.vue` → `loadModelFromUrl(${import.meta.env.BASE_URL}models/usagi.glb, "usagi.glb")` |
| 开发期路径 | `desktop-companion/public/models/usagi.glb` |
| 构建后路径 | `desktop-companion/dist/models/usagi.glb` |
| 资产源头 | `assets/avatars/usagi/export/usagi.glb`（由 `source/usagi.blend` 导出） |
| 当前 GLB | 3,939,856 B，SHA-256 `5FE6AD6817…`（export / public / dist 三处一致） |
| Blender 源 | `assets/avatars/usagi/source/usagi.blend`、`usagi_rigged.blend`（同一内容，含预览灯光与相机） |
| 生成器 | `Khronos glTF Blender I/O v5.3.43`，Blender 5.3.0 |

核验方式：下载 `http://127.0.0.1:1420/models/usagi.glb` 后与 export 逐字节比对哈希，并用 CDP 读取运行中 `__usagiDebug.getDebugState()` 的 `format=glb`、`bones=23`、`clips=[Idle,Blink,EarWiggle,Happy,Sleep]`。

## 2. 资产结构（实测，非设计假设）

由 `source/build_rig_manifest.py` 直接解析 GLB 得出，输出 `assets/avatars/usagi/rig-manifest.json`（71 项检查全通过）：

| 项 | 实测 |
|---|---|
| 节点 / 网格 / 蒙皮 | 46 / 22 / 1 |
| 骨骼 | **23**（1 个 Skin，23 joints，均带 inverseBindMatrix） |
| 蒙皮网格 | **22 个全部蒙皮**，`JOINTS_0`+`WEIGHTS_0` 齐备 |
| 权重 | 每个网格权重和恒为 **1.000**（min=max），未赋权顶点 **0** |
| Morph Targets | `Eye_L` 6、`Eye_R` 6、`Mouth` 11 |
| 动画片段 | 5：`Idle` 4.0s / `Blink` 0.2s / `EarWiggle` 1.2s / `Happy` 1.4s / `Sleep` 4.0s |
| 材质 | 4（`UsagiYellow` / `InnerEarPink` / `FaceInk` / `EyeHighlight`） |

骨骼层级（实际名称）：

```text
UsagiRoot
└── BodyRoot
    ├── Chest
    │   ├── Neck → Head
    │   │            ├── Ear_L_Base → Ear_L_Mid → Ear_L_Tip
    │   │            └── Ear_R_Base → Ear_R_Mid → Ear_R_Tip
    │   ├── Arm_L → Forearm_L → Hand_L
    │   └── Arm_R → Forearm_R → Hand_R
    ├── Leg_L → Shin_L → Foot_L
    └── Leg_R → Shin_R → Foot_R
```

注意：`Arm_*` 挂在 **Chest** 下、`Leg_*` 挂在 **BodyRoot** 下（不是 UsagiRoot），且 `Chest/Neck` 为 VRM Humanoid 兼容预留。写动作时必须按实际父级计算，不能假设对称层级。

## 3. 语义名称映射（`rig-manifest.json → semanticMapping`）

| 逻辑名 | 实际名称 | 说明 |
|---|---|---|
| root | `UsagiRoot` | 整体位移/朝向 |
| bodyRoot | `BodyRoot` | 呼吸、压缩、根骨动作 |
| head | `Head` / `Neck` | 头部姿态 |
| earLeft.base / mid / tip | `Ear_L_Base` / `Ear_L_Mid` / `Ear_L_Tip` | 三段耳链 |
| earRight.base / mid / tip | `Ear_R_Base` / `Ear_R_Mid` / `Ear_R_Tip` | 三段耳链 |
| armLeft / armRight | `Arm_L` / `Arm_R`（+ Forearm/Hand） | 短手，权重与躯干混合 |
| legLeft / legRight | `Leg_L` / `Shin_L` / `Foot_L`（R 同） | 短腿 |
| blinkLeft / blinkRight | mesh `Eye_L` / `Eye_R` 的 morph `blink` | 眨眼 |
| mouthOpen | mesh `Mouth` 的 morph `aa`（首选）/ `oh` / `surprised` | 张嘴 |
| mouthInk | mesh `Mouth` + `MouthInner` | 嘴的两层贴片 |

## 4. Day 1 最小完成标准：单独转一只耳朵

### 4.1 Blender（评估实际蒙皮顶点，非只看顶点组）

`blender --background source/usagi_rigged.blend --python source/inspect_rig.py`
→ `assets/avatars/usagi/validation/rigging/rig-audit.json`

旋转 `Ear_L_Mid` **30°**：

| 测量对象 | 最大位移（BU） |
|---|---|
| `Ear_L`（本耳） | **0.331329** |
| `InnerEar_L`（内耳，必须跟随） | **0.305799** |
| `Ear_R` / `InnerEar_R`（对侧） | **0.0** / **0.0** |
| 五官 16 个网格（眼/眉/腮红/腮纹/嘴/MouthInner） | 全部 **0.0** |
| `UsagiBody`（身体） | **0.0** |

`Ear_R_Mid` 旋转 30° 结果镜像一致。其余姿势测试：BodyRoot 位移 0.1 → 身体 0.1；`Foot_L/R` 旋转 20° → 本脚 0.0536、对侧 0.0；`Arm_L/R` 旋转 20° → 本臂 0.0523、对侧 0.0。

### 4.2 Three.js 运行时（同一套蒙皮在浏览器里复测）

`debugSetBoneRotation` 调试入口 + CDP 在同一帧内采样 `getVertexPosition`（含蒙皮），
→ `assets/avatars/usagi/validation/rigging/runtime-rig-proof.json`

旋转 `Ear_L_Base` **0.44 rad（25°）**：

| 网格 | 运行时最大位移 |
|---|---|
| `Ear_L` | **0.41905** |
| `InnerEar_L` | **0.39639** |
| `Ear_R` / `InnerEar_R` | **0** / **0** |
| `Eye_L` / `Eye_R` / `Mouth` / `MouthInner` / 腮红 / 眉 / 腮纹 / `UsagiBody` / `Tail` | 全部 **0** |

`Ear_R_Base` 旋转 −0.44 结果镜像一致；对照项 `BodyRoot` 旋转 0.2 rad 时全部网格同时位移（0.11–0.58），说明测量本身能捕捉全身动作。

**Day 1 判定：通过。** 转任意一只耳朵时，对应耳网格与内耳正确跟随，其他部位完全不动。

## 5. 表情独立性

| 测试 | 结果 |
|---|---|
| `Eye_L.blink = 1` | 眼 0.0968 位移；另一眼 / 嘴 / 身体 **0** |
| `Mouth.aa = 1` | 嘴 0.0643 位移；眼 **0**；`MouthInner` **0 ← 见下方问题 2** |

## 6. 本轮发现的两个问题

### 问题 1（已在本轮修复）：发布的 GLB 丢失了全部动画片段

首次解析时 `animations: []`，`.blend` 内 `actions: []`、NLA 为空——上一次重建只跑了 `create_usagi.py`（导出时不带动画），漏了动画烘焙步骤。表现是：应用能加载模型、骨骼正常，但 `getDebugState().animation.clips` 为空，只能走程序化待机。

处理：按既有流水线补跑 `create_animations.py`（5 个片段）与 `create_vrm.py`，再 `npm run assets:sync`。修复后 GLB 3,939,856 B / SHA-256 `5FE6AD6817…`，运行时 `clips=[Idle,Blink,EarWiggle,Happy,Sleep]`。

> 流水线顺序：`create_usagi.py` → `create_animations.py` → `create_vrm.py` → 校验 → `assets:sync`。任何只跑第一步的重建都会静默丢掉动画。

### 问题 2（记录，V0.4 前需处理）：`MouthInner` 没有形态键

`MouthInner` 是透出唇内浅色的第二层贴片，`Mouth` 有 11 个形态键（含 aa/oh），而 `MouthInner` 一个都没有。张嘴时墨线轮廓变形、浅色内片不动，两者会错位。修复选项：给 `MouthInner` 同步同一组形态键，或把两层合并成一个网格。V0.2 不驱动嘴型，因此不阻塞。

## 7. 复现命令

```powershell
# 1) 资产结构 / 名称映射（纯 Python，不需要 Blender）
python assets/avatars/usagi/source/build_rig_manifest.py
#    → assets/avatars/usagi/rig-manifest.json

# 2) Blender 侧姿势实测（评估蒙皮后的真实顶点）
& "C:\Program Files\Blender Foundation\Blender 5.3\blender.exe" --background `
  assets/avatars/usagi/source/usagi_rigged.blend --python-exit-code 1 `
  --python assets/avatars/usagi/source/inspect_rig.py
#    → validation/rigging/rig-audit.json、rig-pose-proof.blend

# 3) 运行时实测（需先 npm run dev）
#    debugSetBoneRotation / debugClearBoneRotation 为调试入口，仅测试使用
#    → validation/rigging/runtime-rig-proof.json
```

## 8. 仍需人工确认的事

- 极端角度下的外观（耳根 60°+ 是否穿头、手臂大幅摆动是否破面）需要在 Windows 桌面窗口里看实际画面，自动测量只能证明"有没有动、动了多少"。
- 本轮只在浏览器（Edge + WebView2 同引擎）里实测，**未重跑原生 Tauri 窗口**（需要带 `--remote-debugging-port` 启动桌面程序）。
- 尺寸/朝向按运行时归一化到 1.95 场景单位；若后续改窗口尺寸，需重新核对构图。

## 9. 下一步（V0.2 Day 2 起）

1. Day 2：用 `Ear_L_Base/Mid/Tip`、`Ear_R_Base/Mid/Tip` 做独立耳动曲线（主动动作），加上现有 `EarWiggle` 片段做对照。
2. Day 3：呼吸（`BodyRoot` 缩放/位移，脚底为基准）、随机眨眼（`Eye_*.blink`）、跳跃（`UsagiRoot` 位移 + 压缩 + 耳朵滞后）。
3. Day 4：`AnimationController` 统一所有权与过渡，避免 Mixer、耳朵弹簧、程序化动画同时写同一骨骼。
4. Day 5：状态机与按钮联动（清醒 / 倾听 / 困倦）。
5. Day 6：睡觉 / 唤醒流程；顺手给 `MouthInner` 补形态键。
