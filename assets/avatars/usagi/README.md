# 乌萨奇桌面角色资产（个人同人原型）

本目录是《乌萨奇桌面 3D 角色制作与 VRM 集成计划书》M0–M4 的资产产出。角色为个人非商业同人原型，非官方素材。

## v2.2：修复"3D 不光滑"（重做几何，绑定/表情/动画接口不变）

反馈是造型看起来不光滑。逐项量化后确认问题既不在贴图也不在光照，而在几何与法线：体素融合在四肢根部和脚底留下 33–59° 的硬折边；耳朵两端是平面 n-gon 盖、剖面只有 24 段；内耳 `Solidify` 的 2 mm 翻边形成 90° 硬边；黑眼球与高光小球相交处 40°；眉毛/腮纹用倒角曲线管，每条 31% 的边是 36° 折缝；嘴巴是自交闭合管，42% 的边 >30°、最差 180°；尾巴/眼睛只有 24–32 段。

这一轮只改几何生成与平滑，骨骼命名、权重规则、shape key 名称、材质和动画片段全部保持不变：

- 轮廓改用 **C2 自然三次样条**（原为非均匀 Hermite，只有 C1，每个控制点都带曲率跳变），并零误差复现冻结的比例控制点。
- 身体融合：体素 0.025 → **0.018**，平滑 **1.0 × 45 次**（原 0.68 × 4）。身体最大折角 59.3° → **32.7°**，>30° 的边只占 **0.002%**。
- 耳朵：剖面 C2 样条 + 余弦分布行，两端改为**球面极盖**（不再是平面盖），56×40 段；最大折角 85.3° → **12.7°**。
- 内耳：去掉 Solidify，改成 **0.0018 BU 贴面 decal**；98.8° → **19.4°**。
- 眼睛：48×32 球；白高光从"相交小球"改为**贴眼球的 decal 圆盘**；40.1° → **19.3°**。
- 眉/腮纹：倒角曲线管改成**贴合皮肤的等距带状 decal**，没有管缝、没有开口、没有 180° 自交；眉 36.0° → **1.1–1.7°**。腮纹必须抬到腮红面片之上（0.0225 BU），否则会被挡住——本轮踩到并已修正。
- 嘴：**一条细线 ω**（按人工确认的造型方向）。单一开放笔画：三个峰（两角 + 中央）夹两个下凹，宽 0.17 BU、笔画 0.019 BU；最大折角 180.0° → **0.09°**。这里不能靠加粗来"做满"：0.17 宽的 ω 拐弯半径只有约 0.011，笔画半宽一旦超过它，边缘立刻自己折成 180° 折边（前两版就是这样折的），所以按半径上限取 0.0095。
- 尾巴 24×18 → 44×30 段。
- 下腹：新增一块 hip 体块，盖住体素融合后悬在两腿之间的小底锥尖，裆部不再有悬挂疙瘩；两腿仍分离，脚底接触面保留。
- 耳距：耳中心 ±0.120 → **±0.145**，两耳外轮廓之间留出约 8 px 的可见缝（原来几乎贴合成一整块，像素回归的「两只独立耳朵」也因此一直靠取帧运气通过）。
- 困倦：不再是前倾 62° 趴地，也不躺倒（200×324 竖窗放不下躺平的角色，会被裁切或缩到一半大小），改成**坐着打瞌睡**：身体下沉到站高的 **86.8%**、头微低、耳朵垂下、闭眼。运行时 Sleep 机位改为 5.2 / 0.80，脸始终在画面里。

- [平滑度回归报告](validation/smoothness-report.json)：21 个网格 0 失败（硬折边占比、细分可见度、法线接缝、720×900 预览轮廓高频残差）；正面轮廓残差 **0.36 px**、耳部 **0.15 px**（相机外轮廓最大阶跃 2.6 px，全部是手臂造型转角）。
- [v2.1 / v2.2 前后对照图](validation/comparison/smoothness-v2.1-vs-v2.2.png) · [本轮完整验收](validation/acceptance-v2.2.md)

代价与边界：

- 顶点 33,248 → **61,350**（身体 46,760），GLB 2.31 MB → **4.01 MB**。换到的是硬折边归零、轮廓残差 0.37 px。若更在意体积，把 `BODY_VOXEL_SIZE` 调到 0.020 可回到约 40.8k 顶点，但脚底会重新出现约 49° 折边。
- 仍有少数 >30° 折边，集中在脚底接触面与手臂根部内侧；它们不在正面轮廓上。
- 面部墨线现在是平面 decal：正/侧/3-4 视角与桌面 200×324 显示无差别，但极端侧视角能看到 0.001–0.023 BU 的台阶（腮纹为了压过腮红面片必须抬高）。嘴是实心贴片，所以没有「张嘴开口」，张/合靠 morph 整体变形。
- 本轮重跑了资产/动画/VRM/像素与浏览器交互验证；**未重跑原生 WebView 窗口测试**（需要带调试端口启动桌面程序），原生外壳代码未改动。

## v2.1：在现有绑定上制作真实动画（不改模型）

本轮先核查已有 Armature、23 根骨骼父子关系、21 个网格的蒙皮修改器与归一化权重，并实际测试 Pose 变形；没有重建项目、网格或绑定。

- [绑定核查报告](validation/rigging/rig-audit.json) · [真实 Blender Pose Mode 截图](validation/rigging/pose-mode-screenshot.png)
- 五段导出动画：Idle **4s**、Blink **0.2s**、EarWiggle **1.2s**、Happy **1.4s**、Sleep **4s**。Blink 为眼睛 morph 叠加，其余是互斥骨骼基础动作。
- Happy 双脚实际离地约 **0.32 BU**；Sleep 根骨前倾 **62°**、躺伏后高度为待机的 **57.9%**，耳链弯折。不是只切换表情。
- GLB 通过 Three.js AnimationMixer 播放：单击 Happy、播放结束回待机、困倦 Sleep、定时眨眼和耳动。Happy/Sleep 有独立平滑镜头，避免耳朵裁切或脸被气泡遮挡；窗口仍为 **200×324**。
- VRM 继续走 normalized humanoid / expression / SpringBone，不把 GLB 原骨骼动画叠加到 VRM 上；无约定动画的用户 GLB 仍有程序驱动回退。
- 已预留 speaking 嘴型开关，**没有接入 ASR / TTS / LLM 或启动录音**。
- [动画资产验证](validation/animation/animation-asset.json)：1,181 项通过，含原几何/权重/morph delta/材质/绑定矩阵一致、五片段、表情峰值与循环首尾；[Blender 实播验证](validation/animation/blender-playback.json)：28 项通过。
- [本轮完整验收](validation/acceptance-v2.1.md) · [运行时动画与构图测试](../../../desktop-companion/tests/artifacts/animation/results.json)

### 在 Blender 中播放

打开 [绑定工程](source/usagi_rigged.blend)，空格直接播放 Idle。切换其他动作：进入 Text Editor，选择内嵌的 **Usagi Animation Controls.py**，按 **Alt-P / Run Script**；回到 3D 视图，按 **N → Usagi**，选择动作并点击 Play / Pause。脚本不建模，也不要求启用文件自动执行。控制器同步设置身体及各 shape-key owner 的 active action，避免仅切骨骼而漏掉表情。

### 仅重做动画，不重建造型

```powershell
& "C:\Program Files\Blender Foundation\Blender 5.3\blender.exe" --background `
  assets/avatars/usagi/source/usagi_rigged.blend --python-exit-code 1 `
  --python assets/avatars/usagi/source/create_animations.py
python assets/avatars/usagi/source/verify_animations.py
python assets/avatars/usagi/source/create_vrm.py
# 再进入 desktop-companion 执行 npm run assets:sync
```

Blender 5.3 的 `NLA_TRACKS` 模式曾把 Key 通道导成常量；本项目使用 **ACTIONS 采样 + NLA_TRACK 同名合并**，并验证真实权重曲线，而不是只看 clip 名称。

## v2：按用户上传图纠正造型（上一轮历史）

初版虽通过加载/交互测试，但外观与用户参考不符，不能以测试通过代替造型验收。当前已重做连续宽圆头身、并拢细耳、圆黑眼与白高光、大弧眉、粉腮与四道黑纹、小勾嘴、短小四肢。面部皮肤与贴附五官统一 Head 权重，避免待机转头时腮红穿插；运行时采用 Neutral 色调映射，镜头上移以露出双脚。

- [用户参考与改版前后对照](validation/comparison/visual-comparison.png)
- [真实桌面截图](../../../desktop-companion/tests/artifacts/native-webview.png)
- [当前设计参数](character-spec.md) / [参考来源与限制](reference/notes.md)
- [本轮验收记录](validation/acceptance-v2.md)：静态 89、浏览器交互 31 / 像素 26、原生交互 10 / 窗口像素 11，均通过；前端正式构建通过（仍有体积警告）

自动检查仅验证可量化回归和技术功能，不证明相似度。侧面和背面是三维化推断；第三方 Unity/UniVRM/VRoid 兼容性尚未验证，本轮未重新制作安装包。

## 目录

```text
assets/avatars/usagi/
├── character-spec.md              # 冻结的比例、骨骼命名、表情与验收标准
├── README.md                      # 本文件：制作与重建说明
├── version-record.md              # 工具版本与产物校验值
├── reference/                     # 用户正面参考 + 已废弃的旧草图
│   ├── user-reference.png           # 仅供本地比对，非再分发授权
│   ├── front.png  side.png  back.png # 历史造型探索，不再用于验收
│   ├── face-expressions/          # blink/happy/surprised/sleepy
│   └── notes.md                   # 外部参考资料与授权说明
├── source/                        # 可重复生成的脚本与 Blender 源工程
│   ├── create_reference.py
│   ├── create_usagi.py            # 建模 + 绑定 + 表情 + GLB 导出 + 预览渲染
│   ├── create_vrm.py              # 在 GLB 上追加 VRMC_vrm / VRMC_springBone
│   ├── create_animations.py       # 在现有绑定上烘焙五段动画并导出带动画的 GLB
│   ├── verify_asset.py            # GLB 结构与渲染图静态校验
│   ├── verify_smoothness.py       # 折边/细分/法线接缝/轮廓残差回归
│   ├── create_smoothness_comparison.py # v2.1/v2.2 前后对照图
│   ├── inspect_morph_bounds.py    # 排查 morph 位移的调试工具
│   ├── usagi_blockout.blend       # 分件白模
│   ├── usagi_base.blend           # 融合后的连续网格
│   ├── usagi_rigged.blend         # 带骨骼、权重、表情
│   └── usagi.blend                # 含预览灯光与相机的工程
├── export/
│   ├── usagi.glb                  # 运行时基线
│   └── usagi.vrm                  # VRM 1.0 增强交付（已验证）
└── validation/                    # 预览渲染 + 自动校验报告
```

## 绑定与名称映射

- [rig-manifest.json](../../../assets/avatars/usagi/rig-manifest.json)：GLB 实测的 23 骨层级、22 个蒙皮网格权重、6/6/11 个 morph、5 个片段与语义映射（`source/build_rig_manifest.py`）。
- [validation/rigging/rig-audit.json](validation/rigging/rig-audit.json)：Blender 侧姿势实测（单耳 30°、内耳跟随、五官/身体零位移）。
- [validation/rigging/runtime-rig-proof.json](validation/rigging/runtime-rig-proof.json)：Three.js 运行时同一测试的顶点位移。

## 重建方式

```powershell
# 1. 生成模型、GLB 与预览渲染（约 3 分钟，Cycles）
& "C:\Program Files\Blender Foundation\Blender 5.3\blender.exe" --background `
  --python assets/avatars/usagi/source/create_usagi.py

# 只重建资产、跳过渲染（约 60 秒）
& "C:\Program Files\Blender Foundation\Blender 5.3\blender.exe" --background `
  --python assets/avatars/usagi/source/create_usagi.py -- --skip-renders

# 2. 重新烘焙五段动画并导出带动画的 GLB（几何重建后必须执行，否则 .blend 里没有动画）
& "C:\Program Files\Blender Foundation\Blender 5.3\blender.exe" --background `
  assets/avatars/usagi/source/usagi_rigged.blend --python-exit-code 1 `
  --python assets/avatars/usagi/source/create_animations.py

# 3. 生成 VRM 1.0
python assets/avatars/usagi/source/create_vrm.py

# 4. 静态校验（GLB 结构 + 渲染图比例/配色/双耳）与平滑度回归
python assets/avatars/usagi/source/verify_asset.py
python assets/avatars/usagi/source/verify_smoothness.py

# 5. 同步到桌面程序
cd desktop-companion; npm run assets:sync
```

`create_animations.py` 会用当前 `export/usagi.glb` 生成 `validation/animation/*-before-animation.*` 备份；重建几何后需要先删掉旧备份，否则 `verify_animations.py` 会拿上一版几何做"未变化"对比而失败。

## 资产规格

| 项目 | 数值 |
|---|---|
| Blender 基础网格 | 61,454 顶点 / 61,102 多边形，21 个网格；不等同于导出三角面数 |
| 身体融合 | 体素 0.018 + 平滑 45 次 + hip 体块；身体 46,864 顶点 |
| 表面质量 | 硬折边 (>30°) 占比 0.002%（仅脚底接触面/臂根）；法线接缝 0；正面轮廓残差 0.36 px |
| 材质 | 4 个 PBR，眼睛含顶点色，无外部贴图 |
| 骨骼 | 23 根：主链 5、耳骨 6、前肢 6、后肢 6 |
| 表情 | 眼 6 个 / 嘴 11 个 morph target |
| 高度 | 3.20 Blender 设计单位，运行时归一化到 1.95 |
| 正面 | Blender `-Y` → glTF `+Z` |

## 关键约定

- 耳朵三段骨固定命名 `Ear_L_Base/Mid/Tip`、`Ear_R_Base/Mid/Tip`，运行时靠名字查找，不依赖遍历顺序。
- 导出前必须把全部形态键值清零，否则 Blender 会把 1.0 写入 `mesh.weights`，导致运行时所有表情叠加（本项目已踩过此坑，`verify_asset.py` 有回归断言）。
- VRM 的 `meta.licenseUrl` 必须精确为 `https://vrm.dev/licenses/1.0/`，three-vrm 3.6 不接受其他写法。
- VRM 的 `sleepy`、`sad`、`excited` 不是 1.0 preset，必须放在 `expressions.custom`。

## 授权

《吉伊卡哇》及乌萨奇角色权利归原权利人。本资产仅用于个人、非商业原型，不声称官方授权；公开传播、商业使用或再分发前需另行确认许可。当前基准为用户上传图，仅保留本地视觉比对，不嵌入模型；上传行为本身不代表授予传播权。旧草图为脚本绘制的历史设计探索。
