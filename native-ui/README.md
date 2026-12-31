# Anything Downloader · GPUI 预览版 (`v0.9.0-preview.1`)

Windows x64 解压后直接运行 `anything-native-preview.exe`（已嵌入应用图标与 Windows 版本信息 `0.9.0-preview.1`）。默认模式连接真实 Rust 下载引擎与独立 SQLite 任务库，不会覆盖已安装的正式版 `v0.8.3` 数据、配置或注册表项。请避免同时向同一目录下载同名文件。

## 已接入能力

- **纯原生 `gpui-kit` 架构与壳层（`gpui-kit = "=1.2.0"`）**：主窗口与两个独立弹窗均采用 `gpui_kit::open_window` 托管的**单层 `Root`**（零双层 `Root::new`，统一承载浮层菜单、`AlertDialog`、`Notification` 通知）；主题完全迁移为嵌入式 `src/theme.json` + `ThemeRegistry` + `ActiveTheme` (`cx.theme()`)（零自定义 `Palette` / `rgb(p.xxx)` 残留），浅色/深色模式一键同步并保持 DWM 标题栏一致；壳层采用无边框 `TitleBar`（含侧边栏折叠按钮、Logo、预览标签、`Kbd` 快捷键提示、主题切换与窗口控制三键）、可动画折叠 `Sidebar`（`Ctrl+B`，Lucide 图标与等宽计数徽标）及底部 `StatusBar`；统一 `Microsoft YaHei UI` / `Consolas` 字体体系，全面使用 `GroupBox::fill()`、`v_form()` / `field()` / `Label`、`NumberInput`、`DescriptionList`、`AlertDialog`（`ButtonVariant::Danger`）、`Button`、`Switch`、`Checkbox`、`TabBar::segmented`、`Progress`、`Tag::color(ColorName::...)`、`Empty`、`Alert`、`Separator`、`Scrollbar`、原生 `ContextMenuExt` + `PopupMenuItem`、`AllAssets` 完整 Lucide 图标集及 `EffectTransition` 动效（基准模式自动跳过）。
- **下载与任务列表**：HTTP/HTTPS、HLS/DASH、批量添加与去重、断点续传、暂停/恢复/重试/取消、批量操作、搜索/筛选/排序、万条虚拟列表；支持顶部单步快速添加栏（回车立即下载或唤起独立确认弹窗）、官方矢量图标、行副标题文件大小展示、已完成任务一键 `打开目录`、`Shift` 范围多选、原生分组右键菜单，以及快捷键（`Ctrl+B` 折叠侧栏、`Ctrl+L` 聚焦快速添加、`Space` 暂停/恢复、`Delete` 取消、`Esc` 逐层关闭）。
- **任务高级操作**（宽屏右侧**浮岛化任务详情卡片**，带四周留白、圆角与阴影，展开时自动隐藏列表速度列避免截断）：打开所在目录、复制链接、载入当前信息、重命名、更新直链（暂停态）、优先级调整、排队任务置顶/上移/下移/置底、下载中单任务实时限速、已完成任务 SHA-256 校验，以及仅清理临时残留且保留成品文件的安全移除。
- **资源嗅探与探测**：真实网页媒体嗅探（下载自动携带 Referer）、m3u8/mpd 直链入队、yt-dlp 单视频格式与播放列表探测（需本机可用 yt-dlp）。
- **网络诊断**：默认不发起任何自动请求；支持按需检测出口 IP 与多源风险评估、12 项服务连通性（海外遵循代理、国内固定直连）、单项重测及可取消多线程下载测速。
- **设置中心**：默认目录、并发数、分片数、全局限速（界面统一为 `KB/s` 并兼容 SQLite `global_bps`）、代理模式（系统/直连/自定义，禁用凭证）、媒体工具与画质、冲突策略、保留修改时间、主题与紧凑布局均持久化至独立 SQLite 并实时作用于引擎；Windows 下提供原生目录与可执行文件选择器（`浏览...`）；高级页提供不含敏感头的 JSON 任务导出/导入（导入默认暂停态）；关于页支持按代理设置手动检查 GitHub 最新稳定版本。
- **独立原生弹窗（下载确认与下载进度）**：浏览器扩展推送任务时自动唤起独立**确认下载弹窗**（无需恢复或打开主窗口），支持文件名修改、`Enter` 提交（兼容 IME）、原生目录选择、按需 `探测大小`（文件大小 / MIME / 断点续传能力）、`稍后下载`（存为暂停态）与多批排队；任务启动后自动唤起独立**下载进度弹窗**（可在“设置 → 高级 → 桌面集成”中开关并持久化），展示实时进度条、平滑矢量**实时速率曲线**（三次贝塞尔抗锯齿曲线 + 半透明填充 + 参考线 + 实时末端圆点）、速度、预计剩余时间（ETA）、8 线程分段进度条（可展开明细）、完成后动作（`无操作` / `打开目录` / `自动关闭`）、单任务实时限速、多任务切换及 `打开主界面` / `打开目录` / 暂停 / 恢复 / 取消 / 重试。关闭弹窗不会退出后台程序。
- **浏览器扩展 HTTP 桥接**：默认关闭，按需在 `127.0.0.1:14371` 启动并持久化复用随机 UUID 配对令牌（支持 `重置令牌` 与 `启动时自动开启` 开关）；扩展弹窗（`extension/popup.html`）已提供配对令牌保存/清除入口；所有扩展写入批次均须经独立确认弹窗或扩展页人工确认，强制落盘到本地绝对目录并拒绝自定义代理与后处理指令。
- **Windows 桌面集成（全部可选，托盘/关闭到托盘默认关闭并持久化）**：系统托盘、关闭时隐藏到托盘、开机自启（独立键 `HKCU\...\Run\AnythingGPUIpreview`）、剪贴板链接建议（仅提示不自动下载）、隐藏/最小化窗口自动降频（轮询降至 1 Hz、托盘保持 5 Hz）。
- **迁移、回退与更新校验**：`src/migrate.rs` 已通过 CLI 暴露安全备份迁移与回退（`--migrate-from`、`--rollback-from`，数据目录被占用时返回退出码 `2` 并拒绝修改）；`src/updater.rs` 已集成基于官方公钥的 minisign 验签、版本绑定与暂存清理（关于页当前仅提供只读手动检查最新正式版）。完整 63 项命令 / 10 项事件 / 8 项插件对账与迁移手册见 [发布候选检查表](../docs/gpui/release-checklist.md)。

## 命令行维护参数

- `--version`：打印 `anything-native-preview 0.9.0-preview.1` 并退出。
- `--migrate-from <SOURCE_DB>`：先退出所有实例，从 `v0.8.x` SQLite 数据库只读拷贝校验并迁移到当前 `ANYTHING_GPUI_ROOT`（或默认预览目录），迁移前自动备份旧预览库至 `backups/`；若目录锁被占用则返回退出码 `2`。
- `--rollback-from <BACKUP_DB>`：先退出所有实例，从指定备份恢复 `tasks.sqlite` 并校验可读取任务数。

## 数据隔离与演示模式

- 默认任务库：`%LOCALAPPDATA%\Anything-GPUI-Preview\tasks.sqlite`，默认下载目录为同目录下的 `Downloads`。可通过设置环境变量 `ANYTHING_GPUI_ROOT` 指定独立的绝对目录。
- 启动日志位于临时目录的 `anything-downloader-d01-*` 子目录。
- 添加 `--demo` 或 `--count 10000 --active 32 --seed 42` 可进入纯内存演示模式（不发起下载），`--dark` 可默认启用深色主题。
- 添加 `--bench-secs 10 --bench-out <路径>` 可运行 60 Hz 连续滚动与 10 Hz 进度回放帧率基准（参见 [性能基准报告](../docs/gpui/perf-benchmark.md)）。

## 尚待完成

- 正式安装包（NSIS/DMG/AppImage）、代码签名/公证与生产 minisign 自动更新发布链路尚未接入（正式版 `v0.8.3` 保持不变）。
- 尚未完成 macOS / Linux 实机验证、多显示器/跨 DPI（100%–200%）及微软拼音 IME 候选窗动态验收。
- 同口径 Tauri `dl-app.exe` 与 GPUI 隔离对比及 GPUI **60 s × 3 轮** `10,000/32` 帧率长跑已完成（参见 [性能基准报告](../docs/gpui/perf-benchmark.md)）；硬件级 ETW/PresentMon GPU 呈现时间戳与输入到绘制延迟仍待按需补测。
- 末轮 4 项轻微 UI 细节（代理非自定义禁用底色、高级页底边留白、`860×540` 左侧栏完整可见与滚动提示、异常/重复实例琥珀色提示点）、独立确认/进度弹窗、全面 UI/UX 精修（浮岛化详情面板、平滑矢量速率曲线、快速添加栏、原生右键菜单、Shift 多选、KB/s 限速、托盘/桥接/令牌持久化）以及彻底的 `gpui-kit = "=1.2.0"` 迁移（嵌入式 `theme.json` + `ThemeRegistry` + `cx.theme()`、单层 `Root`、`GroupBox`、`v_form`/`field`/`Label`、`NumberInput`、`DescriptionList`、`AlertDialog`、`Scrollbar`、零 `Palette`/`Root::new` 残留）均已实现并通过独立 UI 复核（20/20 通过，见 [迁移记录](../docs/gpui/status.md)）。
- 已知轻微非阻塞打磨项：`06` 代理禁用输入框在纯主题默认下灰底偏淡、`14` 列表默认自动隐藏滚动条、以及尚未抓拍 `AlertDialog` 打开态截图（仅通过编译与逻辑路径核验）。

## 打包与源码构建

在仓库根目录执行 `pwsh -File scripts/package-gpui.ps1`（已构建时可加 `-SkipBuild`）可在 `.smoke/dist/` 生成便携包、扩展包、`SHA256SUMS.txt` 与预览清单 `gpui-preview-manifest.json`。

在 `native-ui` 目录使用 Rust 1.100.1 和 Windows MSVC 工具链（独立 `Cargo.lock` 仅用于该目录）：

```powershell
cargo +1.100.1 fmt --check
rustfmt +1.100.1 --edition 2024 --check src/shell.rs
cargo +1.100.1 clippy --release --locked --all-targets -- -D warnings
cargo +1.100.1 test --release --locked
cargo +1.100.1 build --release --locked
cargo +1.100.1 run --release --locked -- --count 10000 --active 32 --seed 42 --dark
```
