# 乌萨奇桌面角色资产（个人同人原型）

本目录是《乌萨奇桌面 3D 角色制作与 VRM 集成计划书》M0–M4 的资产产出。角色为个人非商业同人原型，非官方素材。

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
│   ├── verify_asset.py            # GLB 结构与渲染图静态校验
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

## 重建方式

```powershell
# 1. 生成模型、GLB 与预览渲染（约 2 分钟，Cycles）
& "C:\Program Files\Blender Foundation\Blender 5.3\blender.exe" --background `
  --python assets/avatars/usagi/source/create_usagi.py

# 只重建资产、跳过渲染（约 20 秒）
& "C:\Program Files\Blender Foundation\Blender 5.3\blender.exe" --background `
  --python assets/avatars/usagi/source/create_usagi.py -- --skip-renders

# 2. 生成 VRM 1.0
python assets/avatars/usagi/source/create_vrm.py

# 3. 静态校验（GLB 结构 + 渲染图比例/配色/双耳）
python assets/avatars/usagi/source/verify_asset.py

# 4. 同步到桌面程序
cd desktop-companion; npm run assets:sync
```

## 资产规格

| 项目 | 数值 |
|---|---|
| Blender 基础网格 | 33,248 顶点 / 33,242 多边形，21 个网格；不等同于导出三角面数 |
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
