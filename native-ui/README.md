# Anything Downloader · GPUI 全功能预览

Windows x64 解压后直接运行 `anything-native-preview.exe`。默认模式连接真实 Rust 下载引擎与独立 SQLite 任务库，不会覆盖已安装的正式版数据或配置。请避免同时向同一目录下载同名文件。

## 已接入能力

- **下载与任务列表**：HTTP/HTTPS、HLS/DASH、批量添加与去重、断点续传、暂停/恢复/重试/取消、批量操作、搜索/筛选/排序、万条虚拟列表。
- **任务高级操作**（任务详情页）：打开所在目录、复制链接、载入当前信息、重命名、更新直链（暂停态）、优先级调整、排队任务置顶/上移/下移/置底、下载中单任务实时限速、已完成任务 SHA-256 校验，以及仅清理临时残留且保留成品文件的安全移除。
- **资源嗅探与探测**：真实网页媒体嗅探（下载自动携带 Referer）、m3u8/mpd 直链入队、yt-dlp 单视频格式与播放列表探测（需本机可用 yt-dlp）。
- **网络诊断**：默认不发起任何自动请求；支持按需检测出口 IP 与多源风险评估、12 项服务连通性（海外遵循代理、国内固定直连）、单项重测及可取消多线程下载测速。
- **设置中心**：默认目录、并发数、分片数、全局限速、代理模式（系统/直连/自定义，禁用凭证）、媒体工具与画质、冲突策略、保留修改时间、主题与紧凑布局均持久化至独立 SQLite 并实时作用于引擎；Windows 下提供原生目录与可执行文件选择器（`浏览...`）；高级页提供不含敏感头的 JSON 任务导出/导入（导入默认暂停态）；关于页支持按代理设置手动检查 GitHub 最新稳定版本。
- **浏览器扩展 HTTP 桥接**：默认关闭，按需在 `127.0.0.1:14371` 启动并生成随机 UUID 配对令牌；扩展弹窗（`extension/popup.html`）已提供配对令牌保存/清除入口；所有扩展写入批次均须在桌面端人工确认，强制落盘到本地绝对目录并拒绝自定义代理与后处理指令。
- **Windows 桌面集成（全部可选）**：系统托盘、关闭时隐藏到托盘、开机自启（独立键 `HKCU\...\Run\AnythingGPUIpreview`）、剪贴板链接建议（仅提示不自动下载）、隐藏/最小化窗口自动降频（轮询降至 1 Hz、托盘保持 5 Hz）。
- **迁移与回退基础**：`src/migrate.rs` 已实现 v0.8.x SQLite 只读拷贝校验、备份迁移与回退辅助函数（已通过单元测试与端到端回退验证，暂未开放 GUI 一键迁库按钮以防误操作）。

## 数据隔离与演示模式

- 默认任务库：`%LOCALAPPDATA%\Anything-GPUI-Preview\tasks.sqlite`，默认下载目录为同目录下的 `Downloads`。可通过设置环境变量 `ANYTHING_GPUI_ROOT` 指定独立的绝对目录。
- 启动日志位于临时目录的 `anything-downloader-d01-*` 子目录。
- 添加 `--demo` 或 `--count 10000 --active 32 --seed 42` 可进入纯内存演示模式（不发起下载），`--dark` 可默认启用深色主题。
- 添加 `--bench-secs 10 --bench-out <路径>` 可运行 60 Hz 连续滚动与 10 Hz 进度回放帧率基准（参见 [性能基准报告](../docs/gpui/perf-benchmark.md)）。

## 尚待完成

- 安装包制作、签名与自动更新切换流程尚未集成（正式版 `v0.8.x` 保持不变）。
- 尚未完成 macOS / Linux 实机验证、多显示器/跨 DPI（100%–200%）及中文输入法动态验收。
- 同口径 Tauri `dl-app.exe` 桌面端对比、60 s 长跑与 ETW/GPU 呈现时间戳尚待补齐。
- 本轮复审残留的轻微排版建议（标点半/全角统一、高级页留白与代理非自定义态置灰等）将在后续打磨批次处理。

## 从源码构建

在 `native-ui` 目录使用 Rust 1.100.1 和 Windows MSVC 工具链（独立 `Cargo.lock` 仅用于该目录）：

```powershell
cargo +1.100.1 fmt --check
rustfmt +1.100.1 --edition 2024 --check src/shell.rs
cargo +1.100.1 clippy --release --locked --all-targets -- -D warnings
cargo +1.100.1 test --release --locked
cargo +1.100.1 build --release --locked
cargo +1.100.1 run --release --locked -- --count 10000 --active 32 --seed 42 --dark
```
