# Usagi V2 最终资产验收报告

**日期**：2026-12-02　**版本**：`2.4.0-final`　**状态**：全部验证通过，已替换桌面程序默认模型

基于 `v2-b3` 增量开发。C 微绒材质正式选定，法线强度下调 15% 得到 **C-soft**；光照完全冻结；完成手臂与双脚精修；通过全部回归后替换默认模型，并保留完整回滚基线。

---

## 1. 验收结论速览

| 检查项 | 结果 |
|---|---|
| C-soft 法线强度 | `0.60 → 0.51`，GLB `normalTexture.scale = 0.51` ✓ |
| 整体亮度 | 211.90 → 212.02（**+0.06%**，保持不变）✓ |
| 腹部阴影 | R−B 暖度 60.72 → 60.74，**不偏灰，未微调光照** ✓ |
| 手臂 / 双脚精修 | 加厚圆润 / 加宽对称 / 连接曲面顺滑 ✓ |
| 头部 / 耳朵 / 五官 / 主体比例 | 未改动，总高 3.2008 → 3.2017 ✓ |
| 脚底接地 | −0.0008 → −0.0017 ✓ |
| 23 根骨骼 / 权重 | 23 根同名、`bad_weight_vertices = 0` ✓ |
| Morph Targets | Eye_L 6 + Mouth 11，与正式模型逐位一致 ✓ |
| Day 1–3 动画控制器 | 12 actions / GLB 5 clips 同名，5 种模式 0 绑定错误 ✓ |
| GLB 导出 | 结构、扩展、贴图、骨骼、动画全部对齐 ✓ |
| 运行时 | 22 draw calls、0 运行时错误、透明窗口正常 ✓ |
| 默认模型替换 | 已替换，冒烟测试通过 ✓ |
| 回滚基线 | 11 个文件 + SHA256 清单 ✓ |

---

## 2. C-soft 微绒材质

在 C 基础上**仅**降低 Normal Map 强度：`0.60 × 0.85 = 0.51`。基底色、Roughness Map、贴图、UV、光照一律不变。

| 项 | C | C-soft |
|---|---|---|
| `Normal Map Strength` | 0.60 | **0.51** |
| 基底色 | (0.985, 0.868, 0.545) | 同 |
| 粗糙度 / Roughness Map | 0.93 / 0.858–0.973 | 同 |
| 贴图 | 512² `fuzz-normal.png` + `fuzz-roughness.png` | 同 |

材质集合同时保留 A（原始）、B（哑光软胶）、C（原强度）、C-soft 四套，全部设 fake user，可在 `usagi-v2-final.blend` 中随时切换；激活的是 C-soft。

**实机量化**（同相机同光照近景）：

- 高频细节能量 C = 2.4103 → C-soft = 2.2945（**柔和 4.8%**）
- 平均像素差 0.363 / 255（差异极轻，符合"降 15% 强度"的非线性视觉响应）
- 两侧均为细腻均匀绒面纹理，无颗粒、噪点、脏污感，颜色一致

见 `comparison-C-vs-Csoft.png`、`preview-microfuzz-closeup.png`。

---

## 3. 光照冻结与腹部检查

`build_final.py` 继承自 b1 的光照（环境 0.6 / Key 340 / Fill 420 / BellyFill），与 b3 不同。**已整套替换为 b3 光照**（删除 BellyFill，新增 SideKicker 与 BellyBounce，环境色 (0.74,0.71,0.65) @ 0.50，exposure −1.0 不变）。

| 指标（同相机同背景，角色像素） | v2-b3 | v2-final | 变化 |
|---|---|---|---|
| 平均亮度 | 211.90 | 212.02 | **+0.06%** |
| 对比度 σ | 29.50 | 29.42 | −0.08 |
| 整体 R−B 暖度 | 57.37 | 57.38 | +0.01 |
| **腹部区域** R−B 暖度 | 60.72 | **60.74** | +0.02 |
| 腹部亮度 | 222.7 | 222.8 | +0.1 |

腹部 R−B 达 60.7（高暖度），**确认不偏灰**。按规格「如果腹部阴影偏灰，只微调环境补光」——本轮**未触发该条件，环境补光一个参数都没动**。

---

## 4. 手臂与双脚精修

### 4.1 诊断出的两个真实缺陷

先对 b3 连接处做了放大与测量，避免盲改：

1. **手臂**：球心 x=0.83 恰好落在体表半宽 0.82 之外，导致最宽截面直接裸露，出现"台阶"；手臂也偏细。
2. **双脚**：脚顶 z=0.179 低于身体下缘在同 x 处的 z≈0.189，几乎只是"贴"上去，形成尖锐凹角；脚偏窄。

### 4.2 参数变更

| 部件 | v2-b3 | v2-final |
|---|---|---|
| 手臂球心 / 缩放 | (0.83, −0.015, 0.73) / (0.115, 0.160, 0.200) | **(0.815, −0.012, 0.735) / (0.150, 0.180, 0.215)** |
| 肩部连接曲面 | 无 | **新增 `Shoulder_*`** (0.775, −0.012, 0.735) / (0.095, 0.190, 0.235) |
| 脚球心 / 缩放 | (0.29, −0.025, 0.075) / (0.100, 0.165, 0.078) | **(0.285, −0.028, 0.0936) / (0.118, 0.178, 0.098)** |
| 踝部连接曲面 | 无 | **新增 `Ankle_*`** (0.283, −0.024, 0.1476) / (0.132, 0.166, 0.098) |

- 手臂球心内移到体表以内，让渐细段自然长出，同时加厚约 30%、末端保持球面圆润
- 脚加宽 18%、上提嵌入身体，并由踝部曲面填平凹角
- 两组连接曲面与身体使用同一材质、合并进同一网格，不产生额外 draw call

### 4.3 对称性与接地（数值验证）

| 指标 | 值 |
|---|---|
| 左脚宽 / 右脚宽 | 0.2616 / 0.2616（差 **2×10⁻⁶**） |
| 全身镜像平均误差 | 0.0012 |
| 脚底 min_z | −0.0017（旧版 −0.0008） |
| 总高 | 3.2017（旧版 3.2008） |
| 接地顶点数 | 68 |

首轮迭代脚底因 UV 球离散采样落在 `+0.0036`，虽只有 0.14% 身高差，仍把脚与踝整体下移 0.0044 BU 精确对齐回旧接地位置。

见 `comparison-old-new.png`、`comparison-limbs-arm.png`、`comparison-limbs-feet.png`。

### 4.4 未改动项

头部、耳朵、内耳、眼睛、眉毛、嘴巴、腮红、尾巴、PROFILE 主轮廓、骨骼位置与名称、权重算法 —— **全部未改**。权重是按顶点 x/z 程序化计算的，几何改动后自动重算，实测 0 个坏权重顶点。

---

## 5. 工程兼容回归

### 5.1 Blender 资产（`validation/final-verification.json`）

| 项 | 结果 |
|---|---|
| 骨骼 | **23**，名称与顺序不变 |
| 网格 | 21 |
| Actions | **12**（Day 1–3 全套） |
| Morph | Eye_L **6**、Mouth **11** |
| 坏权重顶点 | **0** |
| 内嵌动画控制脚本 | `Usagi Animation Controls.py` ✓ |
| 描边策略 | `no-outline` ✓ |
| 绒面 UV | 6 个网格统一单一 `PlushUV` 图层 ✓ |

### 5.2 GLB 结构

| 项 | 正式旧版 | v2-final |
|---|---|---|
| 大小 | 2,425,688 B | **3,208,368 B**（+32.3%） |
| 骨骼 joints | 23 | 23 |
| 动画 | `Blink/EarWiggle/Happy/Idle/Sleep` | 完全同名 |
| 带 morph 的 primitive | 3 | 3 |
| 网格 | 21 | 21 |
| 扩展 | `KHR_materials_specular` | 同（**未新增扩展**） |
| 贴图 | 0 | 2 张 512² PNG |
| `normalTexture.scale` | — | **0.51** |

体积增量拆解：UV 属性约 350 KB + 微绒贴图 424 KB。

### 5.3 Three.js 运行时（`tests/artifacts/final-asset/report.json`）

| 项 | 旧版 | v2-final |
|---|---|---|
| 骨骼 | 23 | 23 |
| 动画 clips | 5 | 5（同名） |
| **Draw calls** | 22 | **22**（不变） |
| 三角形 | 69,052 | 69,540（+0.7%，来自手脚加厚） |
| Shader 程序 | 5 | 6（+1，normalMap define） |
| GPU 纹理对象 | 4 | 6–7 |
| 绑定错误 | 0 | 0 |
| 运行时错误 | — | **0** |

**动画回归**：idle / happy / sleep / surprised / angry 五种模式，每种 0 绑定错误、1 个运行 action、耳朵骨骼持续运动。

**Morph 回归**：先 `debugHoldExpressions(true)` 冻结控制器再强制取值，`blink / happy / surprised / sleepy` 四种表情权重与旧正式模型**逐位相同**（全部 1.000）。

> 注：直接强制表达式而不冻结控制器会被每帧覆写，产生假阴性；b3 阶段已定位并修正此测试竞态。

**背景与透明窗口**：白色 / 深色桌面背景、真 Alpha 透明窗口截图均正常，轮廓干净无白边黑边。

---

## 6. 默认模型替换与回滚

验收全部通过后执行替换：

| 文件 | 替换前 SHA256 | 替换后 SHA256 |
|---|---|---|
| `assets/avatars/usagi/export/usagi.glb` | `20a07049…` | `393820d3…` |
| `desktop-companion/public/models/usagi.glb` | `20a07049…` | `393820d3…` |

`public/models/usagi.glb` 即 `AvatarStage.vue` 的默认加载路径。

**替换后冒烟测试**（`tests/default-model-smoke.mjs`）：默认启动路径加载成功、23 骨、5 clips、接地、0 绑定错误、**GPU 纹理数 > 4（证明微绒贴图已生效）**、22 draw calls、0 运行时错误 —— `DEFAULT_MODEL_SMOKE_OK`。

**VRM 文件未更新**：应用默认只加载 `usagi.glb`；`usagi.vrm` 是遗留资产，保持旧版原样，并已纳入回滚快照。

**回滚基线**：`assets/avatars/usagi/rollback/pre-v2-final-20261202/`

- `glb/`：旧 `usagi.glb` ×2、`usagi.vrm` ×2
- `blend/`：旧 4 个 Blender 源文件
- `source/`：旧建模与动画构建脚本
- `SHA256SUMS.txt`（11 个文件哈希）+ `README.md`（含一键回滚命令）

---

## 7. 交付物

`assets/avatars/usagi/candidates/v2-final/`

| 文件 | 说明 |
|---|---|
| `usagi-v2-final.blend` | 最终 Blender 源文件（C-soft 激活，A/B/C/C-soft 材质齐全） |
| `usagi-v2-final.glb` | 最终 GLB，已同步为桌面程序默认模型 |
| `preview-front.png` / `preview-45deg.png` / `preview-side.png` | 三视图，720×900 |
| `preview-microfuzz-closeup.png` | 微绒材质近景 |
| `comparison-C-vs-Csoft.png` | C / C-soft 近景对比 |
| `comparison-old-new.png` | 新旧模型全身对比（同相机同光照） |
| `comparison-limbs-arm.png` / `comparison-limbs-feet.png` | 同裁剪框手脚放大对比 |
| `comparison-white-dark-bg.png` | 白 / 深桌面背景实机对比 |
| `textures/` | 可平铺微绒 Normal / Roughness 贴图 |
| `validation/renders/` | 全部原始渲染（含 detail-arms / detail-feet / 迭代图） |
| `validation/final-verification.json` | Blender 回归数据 |
| `source/` | 完整可复现构建、材质、导出、验证、渲染脚本 |

复现命令：

```bash
cd assets/avatars/usagi/candidates/v2-final
blender --background --python source/build_final.py -- --skip-renders   # 几何
blender --background source/usagi_rigged.blend --python source/build_final_animations.py  # 动画
blender --background --python source/finalize_asset.py                  # 光照+UV+材质
blender --background --python source/export_final.py                    # GLB
blender --background --python source/verify_final.py                    # 回归
blender --background --python source/render_final.py                    # 验收图

cd desktop-companion
npm run dev
node tests/final-asset-check.mjs
node tests/default-model-smoke.mjs
```

---

## 8. 备注

- 全程**未**使用 Remesh、全局 Smooth 迭代或截面重建；本轮几何改动仅为三个手臂/脚部球体的参数与两个连接曲面。
- 未修改 AI、语音、交互系统。
- 如需回退，按 `rollback/pre-v2-final-20261202/README.md` 执行。

*本报告对应提交：默认模型已切换至 `393820d3…` 的 v2-final 资产。*
