# 安装与升级测试报告 — Desktop Companion 0.1.0

- 日期：2026-12-04
- 安装包：`Desktop Companion_0.1.0_x64-setup.exe`
- 安装包大小：6,207,393 字节
- 安装包 SHA256：`9c4864cae46a83f72f44865b8ce2ebc0aed6fb009e8291860c58d6dda27148f4`
- 安装后主程序：14,637,056 字节
- 主程序 SHA256：`c967d96c5d7643d8838fffc3fcb2c0d1069c3c95703b1a06c3007d97517417fd`
- 证据：`desktop-companion/tests/artifacts/v04-day7/day7-installed-e2e.json`

## 1. 测试环境

| 项 | 值 |
|---|---|
| 系统 | Windows 11 家庭中文版 10.0.22631 |
| 机型 | Dell G15 5520 |
| 显示器 | 1920×1080 @125%（主）/ 2560×1440 @100% |
| WebView2 Runtime | Evergreen `Edg/158.0.4370.45` |
| 安装范围 | 当前用户（`%LOCALAPPDATA%\Desktop Companion`） |
| 用户数据 | `%APPDATA%\com.personal.desktopcompanion` |

## 2. 结果

| # | 检查 | 结果 | 证据 |
|---|---|---|---|
| 1 | 安装包存在，且只包含产品与卸载器 | PASS | 包内仅 `desktop-companion.exe`（14,637,056 B）与 `uninstall.exe`（79,436 B）；验收探针已被 Cargo feature 隔离 |
| 2 | 安装前已有用户数据可读 | PASS | `PRAGMA integrity_check = ok`，1 条历史轮次 |
| 3 | 无参数首次启动使用正常沙箱 | PASS | 无 `--debug-port` / `--gpu-fallback` / `--no-sandbox`；窗口 250×405（200×324 逻辑 @125%），DPI awareness 2 |
| 4 | Release 在正常沙箱下加载真实页面 | PASS | URL `http://tauri.localhost/`，renderer 1 个、GPU 1 个，页面标题 `Desktop Companion` |
| 5 | Release 逐像素点击穿透可用 | PASS | 透明角 `HTTRANSPARENT (-1)`，角色中心 `HTCLIENT (1)` |
| 6 | 空闲资源采样 | PASS | 69 秒 10 次采样：CPU 0%，工作集峰值 70,574,080 B（约 67.3 MiB），私有字节峰值 41,971,712 B（约 40.0 MiB） |
| 7 | 退出清理与 SQLite checkpoint | PASS | 退出码 0，`-wal` 0 字节，数据可读 |
| 8 | 同版本覆盖安装保留用户数据 | PASS | 安装后 1 条历史仍在，主程序 SHA256 不变 |
| 9 | 卸载删除程序但保留用户数据 | PASS | 安装目录消失、开始菜单快捷方式消失、`%APPDATA%` 数据仍在且可读 |
| 10 | 干净重装后读取既有历史 | PASS | 重装后历史 2 条，快照 `rounds = 2` |
| 11 | 安装包不含验收用探针程序 | PASS | 仅有产品与卸载器两个可执行文件 |

## 3. 未覆盖项

| 项 | 状态 | 原因 |
|---|---|---|
| 从更早版本升级 | NOT TESTED | 0.1.0 之前没有已发布的安装版本 |
| 全机安装（per-machine / Program Files） | NOT TESTED | 当前 NSIS 配置为当前用户安装，未提供全机模式 |
| 开机自启动 | NOT IMPLEMENTED | Day 6/7 范围未实现，设置中无入口 |
| 真实鼠标点击通知区域托盘图标 | NOT TESTED | 通知区域无法由自动化合成点击；托盘命令路径已在原生套件中覆盖 |
| GPU 占用百分比 | NOT TESTED | `Get-Counter` 在该机型未返回 GPU 引擎样本 |

## 4. 结论

安装、首次启动、正常沙箱加载、覆盖安装、卸载、重装与数据保留全部 PASS。
安装包不包含 `--no-sandbox` 默认配置，也不包含验收探针；残余风险仅限于上表未覆盖项。
