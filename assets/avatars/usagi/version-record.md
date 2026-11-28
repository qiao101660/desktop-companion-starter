# 版本与产物记录 — 乌萨奇 v2.3.0

记录日期：2026-11-27（Asia/Shanghai）。v2.3 只修嘴：用户指出 v2.2 的"细线 ω"不对，改回参考图的实心嘴型。骨骼、权重规则、shape key 名称、材质与动画片段未改。

## v2.3 嘴部修订

- 造型：按 [用户参考](reference/front.jpg) 重新描迹（1 位图像素 = 0.01 BU，径向取轮廓后左右对称化）——三个上尖（左右圆钝角 + 中央小峰）、两个浅凹口、宽圆下巴带小下勾，外接约 0.24 × 0.22 BU；内部浅色 V 形贴面单独建 `MouthInner`（复用 `UsagiYellow`，抬高 0.0036 BU）。
- 拓扑：实心贴面为"中心 + 6 圈 × 64 段"的同心环（385 顶点）。环按**角度射线**采样而非弧长均匀采样，否则凹口处的四边形会翻折（实测 179° 硬折边 3.32%）；改后 12.6° / 0 折边。
- 形态键：仍是 `Mouth` 的 11 个（happy/angry/sad/surprised/sleepy/excited/aa/ih/ou/ee/oh），全部为等顶点数的实心开口椭圆，不再是双笔画。
- 材质仍为 4 个（`MouthInner` 复用黄色），导出多一个 `MouthInner` 节点；GLB 3,837,008 B、VRM 3,839,772 B。
- 验证：`verify_asset.py` 通过（含 4 材质、morph 布局、morph 位移 < 0.4）；`verify_smoothness.py` 19 项 0 失败；浏览器 e2e 31/31、像素回归 26/26 通过。
- v2.2 中"嘴最终是一条细线 ω"的结论作废，保留在下方作为历史。

## v2.2 表面平滑修订（历史）

- 轮廓改用 C2 自然三次样条；身体体素 0.025→0.018、平滑 0.68×4→1.0×45；耳 33×24→56×40 段并在两端改用球面极盖；内耳去掉 Solidify 改贴面 decal；眼睛 32×24→48×32，高光由相交小球改贴眼球圆盘；眉/腮纹由倒角曲线管改为贴合皮肤的等距带状 decal；尾巴 24×18→44×30。
- 造型返工：嘴改为一条细线 ω（单一开放笔画，宽 0.17 BU、笔画 0.019 BU；人工确认「太大太重，要细线 ω」）；新增 hip 体块消除裆部悬挂小疙瘩；耳中心 ±0.120→±0.145 让两只耳朵分开；困倦改为坐着打瞌睡（站高 86.8%），不再趴地躺倒。
- 困倦姿态：坐姿打瞌睡，站高 86.8%，Sleep 机位 5.2/0.80；[实播验证](validation/animation/blender-playback.json) 29 项通过。
- [平滑度回归](validation/smoothness-report.json) 21 个网格 0 失败：硬折边（>30°）占比从嘴角 42.4% / 眉 31.2% / 内耳 7.8% / 耳 2.0% 全部降到 0（身体 0.19%→0.002%，仅脚底接触面与臂根）；最大折角 180°/98.8°/85.3°/59.3° → 0.09°/19.2°/12.7°/32.7°；720×900 正面轮廓高频残差 0.36 px（耳部 0.15 px）。
- [前后对照图](validation/comparison/smoothness-v2.1-vs-v2.2.png)；[本轮完整验收](validation/acceptance-v2.2.md)。
- 代价：顶点 33,248→**61,454**（身体 46,864），GLB 2.31 MB→**4.01 MB**。重建不可字节复现（体素 remesh 顶点顺序/浮点不同），但几何与全部校验指标一致。
- 顺带修正 e2e 取帧：像素回归原先会在载入时 Happy 反应中段截图，被压扁的眼睛 morph 导致"圆眼"断言失败；现改为无表情 action 且在播且眼睛 morph 归零后再截图。
- 本轮未重跑原生 WebView 窗口测试（需带调试端口启动桌面程序）；原生外壳代码未改。

## v2.1 动画增量

- Idle 4s / Blink 0.2s / EarWiggle 1.2s / Happy 1.4s / Sleep 4s，30 FPS。
- [现有绑定核验](validation/rigging/rig-audit.json)：23 骨、21 个蒙皮网格，独立耳链实际变形且对侧不受影响。
- [导出内容回归](validation/animation/animation-asset.json)：1,181 项通过；与 v2 备份逐项比对 geometry、normals、joints、weights、indices、morph delta、材质和 inverse bind matrices；初始表情权重全零。
- [Blender 实播](validation/animation/blender-playback.json)：28 项通过，双脚跳离地约 0.32 BU；趴下高度为待机 57.9%；左右耳独立、Blink 峰值与归零、睡眠接地。
- [桌面动画测试](../../../desktop-companion/tests/artifacts/animation/results.json)：24 项通过，含实际骨姿、表情、说话开关、GLB/VRM 隔离，以及 Happy/Sleep 多时刻的 200×324 安全构图。
- 导出采用 ACTIONS 采样、NLA_TRACK 名称合并，规避 Blender 5.3 Key NLA 采样常量问题；源工程内嵌可选的动作控制面板脚本。
- GLB 使用 Mixer；VRM 保留原有 humanoid / SpringBone 路径。未接入实际语音或 LLM 服务。

## 视觉修订

以 [用户上传图](reference/user-reference.png) 为正面基准：奶油黄、连续宽圆头身、并拢细耳、圆黑眼与双高光、大弧眉、双侧粉腮与各四条黑纹、小 omega/勾唇、短手短脚。轮廓采用非均匀 cubic Hermite 插值，消除分段直线；身体面部与五官统一 Head 蒙皮，修复转头时腮红被皮肤裁切。

桌面改 Neutral 色调映射及暖白光，镜头上移使双脚不再被气泡遮挡。眼睛以单 primitive 顶点色容纳黑眼/白高光，保持 `Eye_L` / `Eye_R` 形态键接口稳定；闭眼与眯眼时白高光退入表面内侧。

[实际造型对照](validation/comparison/visual-comparison.png) / [桌面实图](../../../desktop-companion/tests/artifacts/native-webview.png)。

## 本轮核对的工具链

| 工具 | 版本 |
|---|---|
| Blender | 5.3.0 |
| Python / Pillow | 3.12.14 / 12.3.0 |
| Node.js / npm | 22.18.0 / 11.12.0 |
| Rust | 1.95.0 |
| Tauri CLI / API | 2.12.6 / 2.12.5 |
| Three.js / three-vrm | 0.180.0 / 3.6.0 |
| Vue / TypeScript | 3.5.46 / 5.9.3 |
| Vite / vue-tsc | 7.3.8 / 3.3.14 |

## 产物校验值（SHA-256）

| 文件 | 字节 | SHA-256 |
|---|---|---|
| [usagi.glb](export/usagi.glb) | 3,837,008 | `1698C8B97D6B6C4805DA7F3672CE4664CD25F7B859A6285BAD9855AA7F49AFF6` |
| [usagi.vrm](export/usagi.vrm) | 3,839,772 | `4491B0137DE12E885161D73CC4EAA713B17CA863BCA2090040C4125AC3B303E4` |
| [桌面 GLB](../../../desktop-companion/public/models/usagi.glb) | 3,837,008 | 同上，已实际核对（public 与 dist 一致） |
| [桌面 VRM](../../../desktop-companion/public/models/usagi.vrm) | 3,839,772 | 同上，已实际核对 |

## 源文件与规格

- [白模](source/usagi_blockout.blend)：连续头身轮廓和短四肢待融合部件。
- [基础网格](source/usagi_base.blend)：体素 0.018 融合 + 45 次平滑。
- [绑定工程](source/usagi_rigged.blend)：23 骨、权重与形态键。
- [最终工程](source/usagi.blend)：含预览灯光和相机。
- Blender 基础网格合计 61,360 顶点 / 61,110 多边形，22 个网格；不是 glTF 三角面统计。身体 46,864 顶点。
- 表面质量：硬折边（>30°）0.002%（仅脚底/臂根）、法线接缝 0、正面轮廓残差 0.36 px。
- 4 个无外部贴图 PBR 材质，详见 [设计规格](character-spec.md)。
- 眼 6 / 嘴 11 个形态键；总高 3.20 BU，运行时归一化 1.95，脚底接地。

## VRM 与边界

- 17 根 humanoid 映射，其中 15 根为必需骨；Chest/Neck 为附加骨。
- Preset：blink、happy、surprised、angry、aa、ih、ou、ee、oh；custom：sleepy、sad、excited。
- `ear.L` / `ear.R` 各三关节，three-vrm 运行时共四个模拟节段。
- 精确 license URL：`https://vrm.dev/licenses/1.0/`；`avatarPermission=onlyAuthor`、禁止再分发等为保守限制，不构成原角色授权。
- 非标准人形 T-pose；仅对本项目 three-vrm 路径做运行验证，未验证 Unity UniVRM、VRoid、其他宿主或重定向。
- 未加入 M5 语音/LLM/数据库，未制作新的 release 安装包。

## 再生成要求

修改生成器后依次重建 Blender、封装 VRM、静态验证、同步前端，重跑浏览器/原生交互与像素回归；人工重新打开实际渲染图和桌面截图，再更新本记录的统计与哈希。不可把旧截图或旧测试报告当作新模型的证据。
