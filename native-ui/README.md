# Anything Downloader (`v0.9.0`)

纯原生 Rust **GPUI (`gpui-kit = "=1.2.0"`)** 桌面客户端，复用现有 `dl-engine` 下载核心、`data.db` 任务库与浏览器扩展 HTTP 桥接协议。

## 核心特性

- **原生 GPU 渲染与单层 `Root` 壳层**：无边框 `TitleBar`、可折叠 `Sidebar`（`Ctrl+B`）、底部 `StatusBar`、浅色/深色主题一键同步（含 Windows DWM 标题栏），完整简体中文界面与内置 Toast。
- **下载与任务管理**：HTTP/HTTPS、HLS/DASH、批量添加去重、断点续传、暂停/恢复/重试/取消、万条虚拟列表、顶部单步快添栏、全文正文搜索（`正文命中` 标签）、原生拖拽排队排序、浮岛任务详情面板、单任务与全局限速、SHA-256 校验、安全移除与 JSON 导入/导出。
- **独立多窗口体验**：浏览器扩展推送唤起**确认下载弹窗**、任务启动唤起**下载进度弹窗**（含平滑矢量 `AreaChart` 曲线、8 线程分段进度与 30 秒可取消电源倒计时）、完成唤起**下载完成浮窗**、网络诊断提供独立**下载带宽测速窗口**（自动多节点并发探测与回退）。
- **网络与扩展**：出口 IP 与多源风险评估、12 项服务连通性、镜像延迟测速、本地扩展 HTTP 桥接（`127.0.0.1:14371`，人工确认落盘）与默认关闭的局域网远程添加（`9462`，配对令牌 + SVG 二维码）。
- **平滑升级与验签更新**：默认复用 `v0.8.x` 数据目录与 `data.db`（Windows：`%APPDATA%\anything-downloader\data.db`）；若无 `data.db` 但存在旧预览库 `tasks.sqlite`，启动时自动无损复制迁移。关于页支持按代理手动检查 `latest.json`、下载并通过内置 minisign 公钥验签，经确认后启动安装器。

## 命令行维护参数

- `--version`：打印 `anything-downloader <version>` 并退出。
- `--migrate-from <SOURCE_DB>`：退出所有实例后，将指定 SQLite 任务库校验备份并迁移为 `data.db`（占用时返回退出码 `2`）。
- `--rollback-from <BACKUP_DB>`：退出所有实例后，从备份恢复 `data.db`。
- `--demo` / `--count <N> --active <M> --seed <S>`：纯内存演示模式；`--dark` 默认深色；`--bench-secs <S> --bench-out <PATH>` 运行性能基准。

## 环境变量隔离

- 设置绝对路径 `ANYTHING_GPUI_ROOT`（或 `ANYTHING_DL_DATA_DIR`）即可将任务库、日志与默认下载目录（`<root>/Downloads`）完全隔离，不影响系统正式数据。

## 打包与源码构建

```powershell
# Windows 打包（可选 -IncludeSidecars / -SkipBuild / -RequireInstaller）
pwsh -NoProfile -File scripts/package-gpui.ps1 -OutDir .smoke/dist -SkipBuild -RequireInstaller
```

```powershell
cd native-ui
cargo +1.100.1 fmt --check
rustfmt +1.100.1 --edition 2024 --check src/shell.rs
cargo +1.100.1 clippy --release --locked --all-targets -- -D warnings
cargo +1.100.1 test --release --locked
cargo +1.100.1 build --release --locked
```

macOS / Linux 打包分别为 `scripts/package-gpui-macos.sh` 与 `scripts/package-gpui-linux.sh`。正式发布流程与 minisign 签名见 [docs/RELEASE.md](../docs/RELEASE.md)。
