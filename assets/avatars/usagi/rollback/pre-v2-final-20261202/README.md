# 回滚基线 — 替换 v2-final 之前（2026-12-02）

桌面程序默认模型由 `public/models/usagi.glb` 切换为 `v2-final` 前的**完整快照**。
所有哈希见 `SHA256SUMS.txt`。

## 内容

| 路径 | 说明 |
|---|---|
| `glb/usagi.glb` | 旧正式 GLB（`assets/avatars/usagi/export/usagi.glb`），SHA256 `20a07049…` |
| `glb/public-models-usagi.glb` | 旧运行时默认模型（`public/models/usagi.glb`），与上面同一文件 |
| `glb/usagi.vrm` / `glb/public-models-usagi.vrm` | 旧 VRM，SHA256 `4fbd4a43…` |
| `blend/*.blend` | 旧 4 个 Blender 源文件（rigged / base / blockout / usagi） |
| `source/*.py` | 旧建模与动画构建脚本 |

## 回滚步骤

```bash
cd D:/code/desktop-companion-starter
cp assets/avatars/usagi/rollback/pre-v2-final-20261202/glb/usagi.glb assets/avatars/usagi/export/usagi.glb
cp assets/avatars/usagi/rollback/pre-v2-final-20261202/glb/public-models-usagi.glb desktop-companion/public/models/usagi.glb
cp assets/avatars/usagi/rollback/pre-v2-final-20261202/blend/*.blend assets/avatars/usagi/source/
```

重启 dev server / 桌面程序即可。回滚后可用 `sha256sum -c SHA256SUMS.txt` 校验。

## 注意

- VRM 文件**未随 v2-final 更新**：桌面程序默认只加载 `usagi.glb`（见
  `AvatarStage.vue`），VRM 为遗留资产。本快照同时保留了旧 VRM，需要时可原样还原。
- v2-final 的完整源文件在 `assets/avatars/usagi/candidates/v2-final/`，
  包括 `usagi-v2-final.blend`、构建脚本、贴图与验收资料。
