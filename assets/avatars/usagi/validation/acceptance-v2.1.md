# v2.1 现有绑定核验与真实动画验收

日期：2026-11-27（Asia/Shanghai）。在现有项目和现有模型上继续优化；没有重建项目、网格、造型、材质或绑定。桌宠仍为 200×324 逻辑像素，125% DPI 下约 250×405 物理像素，尺寸判断允许 ±1 逻辑像素舍入。

## 绑定是否真实可用

结论：**已有绑定真实且可变形，不是只有骨架显示。**

- 23 根骨骼、21 个蒙皮网格，33,248 个 Blender 顶点，4 材质。
- 主链 UsagiRoot → BodyRoot → Chest → Neck → Head；左右耳各 Base → Mid → Tip，独立挂在 Head 下。双臂、双腿各三段。完整父子表、权重覆盖、权重和、Armature 修改器及变形结果见 [实际核查 JSON](rigging/rig-audit.json)。
- 耳骨 Pose 使对应网格最大位移约 0.33136 BU，对侧耳位移 0；BodyRoot 位移约 0.1 BU，Foot 骨影响约 0.06107 BU。双脚原本就是 UsagiBody 网格的一部分，不要求另外造两只脚。
- [真实 Blender Pose Mode 截图](rigging/pose-mode-screenshot.png)：已有工程、骨骼穿透显示、骨名和展开的 Outliner；并非重画的示意图。Solid 材质视图里的眼睛呈灰色是视口显示，不是导出材质回退。

## 五个真实导出片段

| Clip | 时长 | 播放策略 | 可观察内容 |
|---|---:|---|---|
| Idle | 4s | 循环 | 呼吸、头/手轻动、双耳微动 |
| Blink | 0.2s | 眼睛 morph 叠加 | 双眼闭合并恢复；不覆盖身体骨骼 |
| EarWiggle | 1.2s | 单次，回基础动作 | 左右错峰，三段耳链弯折 |
| Happy | 1.4s | 单次，回 Idle 或 Sleep | 预备压缩、腾空、落地；同步开心眼嘴 |
| Sleep | 4s | 循环 | 根骨前倾 62°、低伏姿态、耳链弯折、困倦表情和呼吸 |

[Blender 实播数值](animation/blender-playback.json)不是只读关键帧名称：它对实际 evaluated mesh 采样。Happy 两只 Foot 顶点组都离地超过 0.29 BU，目标峰值 0.32 BU；Sleep 高度为站立的 57.9%，前后纵深增加，接地误差小于 0.0001 BU。

[真实运行截图：待机 / 开心腾空 / 趴下](animation/runtime-poses.png)。另外有 [Blink](../../../../desktop-companion/tests/artifacts/animation/blink.png) 和 [EarWiggle](../../../../desktop-companion/tests/artifacts/animation/ear-wiggle.png)。

## 运行时集成及构图

- GLB 使用 AnimationMixer；骨骼基础动作互斥淡化，脸部通道单独管理。Happy/Sleep 期间不叠加随机 Blink，避免整组 morph 写入冲突；保留惊讶、表达值 hold、导入与重载。
- 修复真实截图发现的两个问题：Happy 耳尖撞顶部，Sleep 脸被气泡遮住。Happy 相机 z=6.3 / targetY=.88；Sleep z=6 / targetY=.55；正常播放平滑过渡，确定性采样立即构图。Idle 恢复原机位。
- 安全框以 **200×324** 视口的 x=8…192、y=32…263 为界，基于真实 skinned/morph 顶点包围盒投影，检查 Happy 七个时刻和 Sleep 四个时刻；没有通过放宽边界来掩盖裁切。
- VRM 保留 normalized humanoid / expression / SpringBone，不调用 raw-bone GLB Mixer。导出数据虽带 clips，但本轮不承诺 VRM 重定向播放五段动作。
- speaking 仅是 `setSpeaking(boolean)` 和 Mouth.aa 口型控制，包含停止归零及 hold 保护；没有录音、ASR、TTS、LLM 或外部服务。

## 最终实际执行结果

最后在完成源工程控制器集成后完整重跑动画生成、校验、VRM 封装、模型同步、前端构建及下列测试。全部 exit 0。

| 验证 | 结果 | 证据 |
|---|---:|---|
| 动画导出、未改几何/权重/材质、morph 峰值、循环首尾 | 1,181 / 1,181 | [动画资产报告](animation/animation-asset.json) |
| Blender 实际动作与蒙皮脚底/睡姿/耳动/表情 | 28 / 28 | [实播报告](animation/blender-playback.json) |
| 原资产结构、VRM 和原渲染图静态回归 | 89 / 89 | [静态报告](asset-verification.json) |
| 新增 Mixer / 说话 / hold / 隔离 / 构图 | 24 / 24 | [动画 E2E](../../../../desktop-companion/tests/artifacts/animation/results.json) |
| 原浏览器交互回归 | 31 / 31 | [浏览器报告](../../../../desktop-companion/tests/artifacts/results.json) |
| 原浏览器像素回归 | 26 / 26 | [像素报告](../../../../desktop-companion/tests/artifacts/runtime-verification.json) |
| 原生 WebView 交互 | 10 / 10 | [原生交互报告](../../../../desktop-companion/tests/artifacts/native-webview-results.json) |
| 原生窗口、置顶、透明与像素 | 11 / 11 | [原生报告](../../../../desktop-companion/tests/artifacts/native-verification.json) |
| TypeScript + Vite 正式构建 | 通过 | 最终 JS 860.51 kB，gzip 229.71 kB，仍有 >500 kB 提示 |
| 导出与 public 模型同步 | SHA-256 一致 | [最终大小与哈希](../version-record.md) |

静态原渲染图用于已有造型回归，不冒充本轮动画截图；动画证据为 Blender 实播采样及本轮浏览器新截图。数量不代表艺术质量或官方认证。

## Blender 源工程使用

打开 [绑定工程](../source/usagi_rigged.blend)，空格直接播放 Idle。要切换其他片段：Text Editor 选择内嵌 **Usagi Animation Controls.py**，Alt-P 运行；3D 视图 N → Usagi → 选择片段 → Play / Pause。无需允许文件自动执行。源工程用同步 active actions 预览，NLA tracks 保留作导出合并及检查用途。

Blender 5.3 的 NLA_TRACKS 采样曾将 Key 权重导出成常量，因此最终采用 ACTIONS 采样 + NLA_TRACK 同名合并。不能只凭五个 clip 名称判断通过；本轮已检查每帧权重、实际 Blink 峰值、Happy/Sleep 表情和原生运行。

## 明确未做

没有继续改外观、重新建模、重建工程、接语音/LLM 服务或制作 release 安装包；未验证 Unity UniVRM / VRoid 的外部兼容性。同人角色仍仅限个人非商业原型，不构成角色授权。
