# v2 用户参考校准验收记录

> 本页保留上一轮造型校准的历史数据；当前绑定核查、真实动画和最新构建回归见 [v2.1 验收](acceptance-v2.1.md)。

日期：2026-11-27（Asia/Shanghai）。范围：M0–M4 造型修订、源工程与导出、桌面运行验证；不含 M5。

## 视觉证据

- [用户参考 / 旧版 / 新版](comparison/visual-comparison.png)：以相同总高对比；新版是三维化近似，不是官方建模或 2D 原图复刻。
- [正面](renders/front.png)、[侧面](renders/side.png)、[背面](renders/back.png) 已实际打开检查；侧背是推断造型。
- [眨眼近景](expressions/blink.png)：闭眼时无残留白高光。
- [桌面原生截图](../../../../desktop-companion/tests/artifacts/native-webview.png)、[开心互动截图](../../../../desktop-companion/tests/artifacts/happy.png) 已实际打开检查：右腮完整、四条斜纹可见，外轮廓平滑，双脚在气泡上方可见。

修复过的真实视觉问题：旧版耳距过大、眼睛细长、眉/腮/嘴辨识度不足、四肢过长；本轮中间版本出现面部蒙皮不一致导致右腮穿插，已通过整块面部与五官共同跟随 Head 修复，而非放宽图像检查。

## 最终实际执行结果

| 验证 | 结果 | 证据 |
|---|---|---|
| Blender 构建与 GLB / VRM 封装 | 成功 | [构建日志](build-v2.log)、[Blender 统计](blender-asset.json) |
| 静态资产回归 | 89/89 | [结构与渲染报告](asset-verification.json) |
| 浏览器 GLB/VRM、交互、导入失败恢复 | 31/31，无运行时错误 | [端到端报告](../../../../desktop-companion/tests/artifacts/results.json) |
| 浏览器截图像素 | 26/26 | [像素报告](../../../../desktop-companion/tests/artifacts/runtime-verification.json) |
| 原生 WebView 交互 | 10/10 | [原生交互报告](../../../../desktop-companion/tests/artifacts/native-webview-results.json) |
| 原生窗口几何、置顶、透明与像素 | 11/11 | [原生验收报告](../../../../desktop-companion/tests/artifacts/native-verification.json) |
| TypeScript 与 Vite 正式前端构建 | 成功 | `npm run build`，保留约 837 kB 的 chunk 体积警告 |
| 源脚本语法 | 4/4 | 生成器、VRM 封装、静态检查、对照图脚本均通过 Python AST 解析 |
| 导出物与前端模型一致性 | SHA-256 一致 | [版本与哈希](../version-record.md) |

浏览器首轮复验曾在低帧率下因固定等待 1900ms 误测为初始 happy 尚未结束；已改为等候真实 morph 权重归零，而不是降低零权重要求。随后完整重跑通过。像素嘴形使用归一化轮廓比较，平移同一 neutral 图不会误报开心表情。

## 可量化的最终图像数据

浏览器角色包围盒约 340×500，宽高比 0.680；两眼约 34×34px，均有浅色高光；两侧粉腮均含四个独立黑纹。待机勾唇与开心开口的归一化形状差异约 0.865，不以不适用的“开心嘴高度翻倍”判断。

这些数值只用于回归，不是相似度评分。是否满意仍需用户按参考图查看实际效果。

## 未验证 / 不作承诺

- 未在 Unity UniVRM、VRoid 或其他第三方宿主中再导入；非标准人形 T-pose。
- 未重新制作 release 安装包；当前启动的是 Tauri dev 桌面程序，正式前端构建已通过。
- 未加入语音、LLM、数据库和 M5 其他功能。
- 个人非商业同人原型；原角色和用户参考图的权利不因建模而转移，禁止将此记录当作公开传播或商业使用许可。
