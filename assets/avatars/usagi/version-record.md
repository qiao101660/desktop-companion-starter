# 版本与产物记录 — 乌萨奇 v2.1.0

记录日期：2026-11-27（Asia/Shanghai）。v2.1 只在已有绑定上增加真实动画和播放控制，不重建造型、几何或权重；v2.0 的视觉修订记录保留在下方。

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
| [usagi.glb](export/usagi.glb) | 2,314,284 | `0116D5D693BE175C1A0DE8E358A46B8CE1C8F5566FDE6303580825F5FC961733` |
| [usagi.vrm](export/usagi.vrm) | 2,317,068 | `4D13B14E2467FDE9F61C0415F3D4C264CE74FDD8BF9588E17E1308F64BDCBDD5` |
| [桌面 GLB](../../../desktop-companion/public/models/usagi.glb) | 2,314,284 | 同上，已实际核对 |
| [桌面 VRM](../../../desktop-companion/public/models/usagi.vrm) | 2,317,068 | 同上，已实际核对 |

## 源文件与规格

- [白模](source/usagi_blockout.blend)：连续头身轮廓和短四肢待融合部件。
- [基础网格](source/usagi_base.blend)：体素融合与平滑。
- [绑定工程](source/usagi_rigged.blend)：23 骨、权重与形态键。
- [最终工程](source/usagi.blend)：含预览灯光和相机。
- Blender 基础网格合计 33,248 顶点 / 33,242 多边形，21 个网格；不是 glTF 三角面统计。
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
