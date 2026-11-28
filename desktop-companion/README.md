# Desktop Companion · Usagi

一个 Windows 桌面二次元 3D 陪伴助手。当前为 M0–M4 阶段：乌萨奇（Usagi）同人 3D 角色、Tauri 透明悬浮窗、Three.js 渲染、骨骼与表情驱动、耳骨摆动、情绪状态与点击互动。

角色为**个人非商业同人原型**，《吉伊卡哇》及乌萨奇相关权利归原权利人，非官方素材。

## 当前实现

- Tauri 2 + Rust 桌面容器，透明、无边框、置顶窗口
- Vue 3 + TypeScript + Vite
- Three.js 0.180 + `@pixiv/three-vrm` 3.6
- 用户参考校准的 v2.2 乌萨奇 GLB（Blender 基础网格 60,783 顶点 / 21 网格 / 23 骨；每眼 6、嘴 11 个 morph target）
- 运行时基线 **GLB**，同时提供经本项目验证的 **VRM 1.0**（17 根 Humanoid 映射含 15 必需骨、表情绑定、双耳 SpringBone）
- GLB 内置真实 Idle / Blink / EarWiggle / Happy / Sleep 五段动画，以 AnimationMixer 播放和交叉淡化；单击跳跃后回待机、困倦趴下、随机眨眼和独立耳动
- Happy / Sleep 平滑调整镜头避免裁切，透明置顶窗口保持 200×324
- VRM 保留 normalized humanoid / expression / SpringBone；不叠加 GLB raw-bone Mixer；无约定动画的用户 GLB 保留程序驱动回退
- `setSpeaking(boolean)` 预留实际 Mouth.aa 口型开关，但没有录音或 ASR / TTS / LLM 服务
- 三种情绪：清醒 / 倾听 / 困倦，单击互动、双击惊讶
- 支持运行时导入本地 `.vrm` 或 `.glb` 模型
- 加载失败自动保留上一个可用模型，并提供占位角色兜底

## 当前造型（v2.2）

初版外观与用户上传图有偏差，已重做并拢细耳、宽圆头身、圆眼高光、弧眉、粉腮与黑纹、勾唇和短手脚；修复转头时腮红穿插，并调整光照与镜头，露出短脚。

v2.2 修的是"看起来不光滑"：轮廓改 C2 样条、身体体素 0.018 + 45 次平滑、耳两端改球面极盖、内耳去掉 Solidify、眼高光改贴面圆盘、眉/腮纹改贴合皮肤的带状 decal、嘴改实心星形贴面。硬折边（>30°）从嘴角 42.4% / 眉 31.2% / 内耳 7.8% / 耳 2.0% 全部降到 0（身体仅剩 0.002%，脚底与臂根），720×900 正面轮廓高频残差 0.36 px；代价是顶点 33,248 → 60,783、GLB 2.31 MB → 3.89 MB。同一轮还补了 hip 体块（消除裆部悬挂疙瘩）、把耳距拉到 ±0.145（两耳分开），并把困倦从趴地改成坐姿打瞌睡（站高 86.8%，脸始终在画面内，Sleep 机位 5.2/0.80）。

[平滑度回归报告](../assets/avatars/usagi/validation/smoothness-report.json) · [v2.1/v2.2 前后对照](../assets/avatars/usagi/validation/comparison/smoothness-v2.1-vs-v2.2.png) · [参考 / 旧版 / 新版对照](../assets/avatars/usagi/validation/comparison/visual-comparison.png) · [原生桌面截图](tests/artifacts/native-webview.png)

造型需按实际图人工复核，测试通过不等于官方相似度认证。参考只有正面，侧背为建模推断；本轮未新打 release 安装包，也未重跑原生窗口测试（原生外壳代码未改）。

## 运行环境

Windows 10 / 11：

1. Node.js 22.12+ 和 npm
2. Rust stable + Windows MSVC 工具链
3. Visual Studio 2022 Build Tools（Desktop development with C++）
4. Microsoft Edge WebView2 Runtime

Tauri 前置要求见 https://v2.tauri.app/start/prerequisites/

## 启动

```powershell
npm install
npm run tauri -- dev
```

只预览 3D 场景（浏览器，无窗口拖动/最小化）：

```powershell
npm run dev
```

## 角色资产

资产与生成脚本在仓库根的 `../assets/avatars/usagi/`：

- `character-spec.md`：冻结的比例、骨骼命名、表情与验收标准
- `rig-manifest.json`：从实际 GLB 解析出的骨骼/蒙皮/权重/morph/片段与语义名称映射（`source/build_rig_manifest.py` 生成）
- [docs/avatar-rig-audit.md](docs/avatar-rig-audit.md)：V0.2 Day 1 绑定核验实测（左右耳独立、内耳跟随、五官隔离、手脚可动）
- `source/create_usagi.py`：Blender 建模 + 绑定 + 表情 + GLB 导出 + 预览渲染
- `source/create_animations.py`：在现有绑定上烘焙五段动画并导出带动画的 GLB
- `source/create_vrm.py`：在 GLB 上追加 `VRMC_vrm` / `VRMC_springBone`
- `source/verify_smoothness.py`：硬折边 / 细分可见度 / 法线接缝 / 轮廓残差的平滑度回归
- `export/usagi.glb`、`export/usagi.vrm`
- `validation/`：四视图、表情渲染与自动校验报告（含 `smoothness-report.json`）

修改资产后同步到前端：

```powershell
npm run assets:sync
```

详细说明见 [资产说明](../assets/avatars/usagi/README.md) 与 [版本记录](../assets/avatars/usagi/version-record.md)。v2.2 已重建几何并重新烘焙动画；如需再次重建，按资产说明里的顺序执行（建模 → 动画 → VRM → 平滑度/静态校验 → sync）。打开 [绑定工程](../assets/avatars/usagi/source/usagi_rigged.blend)，空格可播放 Idle；Text Editor 运行内嵌的 Usagi Animation Controls.py 后，通过 N → Usagi 面板切换全部动作。

## 测试

```powershell
# 需要先 npm run dev（浏览器端到端，含 GLB/VRM 双路径与失败恢复）
npm run test:avatar
npm run test:avatar:pixels   # 截图像素级校验（Pillow）
node tests/animation-e2e.mjs # 24 项真实 clip / speaking / hold / 动作安全构图检查

# 原生窗口验收（需带 WebView2 调试端口启动）
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS='--remote-debugging-port=9333'
npm run tauri -- dev
npm run test:native          # 另开一个终端
npm run test:native:pixels
```

测试产物写入 `tests/artifacts/`（截图与 JSON 报告）。

## 构建 Windows 安装包

```powershell
npm run tauri -- build
```

NSIS 安装包输出到 `src-tauri/target/release/bundle/nsis/`。

## 目录结构

```text
src/
  avatar/
    UsagiScene.ts           # 场景、模型加载、骨骼/表情驱动、交互
    fallbackAvatar.ts       # 资源缺失时的程序化兜底角色
  components/
    AvatarStage.vue         # Canvas 生命周期与对外 API
  App.vue                   # 浮层界面、情绪切换、导入、窗口按钮
  style.css
  main.ts
scripts/sync-assets.mjs     # 资产同步
tests/                      # 端到端与像素级验收
src-tauri/                  # Tauri 配置、权限与 Rust 入口
public/models/              # 运行时模型（由 assets:sync 生成）
```

## 当前边界

未接入 ASR、LLM、TTS、SQLite、系统托盘、开机启动、鼠标穿透和复杂动作库（计划书 M5 及以后）。

透明窗口依赖 WebView2 与桌面合成环境。若出现白底或黑底，先确认 WebView2 Runtime 已安装并更新，再检查 `tauri.conf.json` 的 `transparent`、`noRedirectionBitmap` 与 `src/style.css` 的页面背景。

## 已知取舍

- 角色不是 VRM 规范意义上的 T-pose 绑定：`three-vrm` 能正确加载并驱动，15 根 Humanoid 骨骼与表情、SpringBone 均验证通过，但**未通过第三方 VRM 工具（如 VRoid Studio / Unity UniVRM）的再导入验证**。若要对外分发 `.vrm`，需先完成该项验证。
- 尾部与脸颊标记使用独立网格，不参与面部 morph；带约定动画的 GLB 耳骨由导出 clip 驱动，VRM 耳骨由 SpringBone 驱动，无动画 GLB 才使用程序阻尼回退，各路径不会叠加。
- 构建仍有大于 500 kB 的单 JS 包提示（Three.js + three-vrm），当前未做代码分割。
- 五个 authored clips 在 GLB 路径验收；VRM 内虽保留同份导出数据，当前不提供这些 raw-bone clips 的 VRM 重定向播放承诺。
