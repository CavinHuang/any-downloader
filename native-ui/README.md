# Anything Downloader · GPUI 预览版 (`v0.9.0-preview.1`)

Windows x64 解压后直接运行 `anything-native-preview.exe`（已嵌入应用图标与 Windows 版本信息 `0.9.0-preview.1`）。默认模式连接真实 Rust 下载引擎与独立 SQLite 任务库，不会覆盖已安装的正式版 `v0.8.3` 数据、配置或注册表项。请避免同时向同一目录下载同名文件。

## 已接入能力

- **纯原生 `gpui-kit` 架构与壳层（`gpui-kit = "=1.2.0"`）**：主窗口与两个独立弹窗均采用 `gpui_kit::open_window` 托管的**单层 `Root`**（零双层 `Root::new`，统一承载浮层菜单、`AlertDialog`、`Notification` 通知）；启动时启用 `gpui_kit::component::set_locale("zh-CN")` 内置简体中文语言包（分页按钮等组件文案全面中文化），应用内 Toast 固定于右下角状态栏上方（`Anchor::BottomRight`、`margins.bottom = 42px`）避免遮挡快捷栏或状态栏；主题完全迁移为嵌入式 `src/theme.json` + `ThemeRegistry` + `ActiveTheme` (`cx.theme()`)（含 `link` 与弹窗半透明 `overlay` 遮罩令牌，零自定义 `Palette` / `rgb(p.xxx)` 残留），浅色/深色模式一键同步并保持 DWM 标题栏一致；壳层采用无边框 `TitleBar`、可动画折叠 `Sidebar`（`Ctrl+B`）及底部 `StatusBar`；统一 `Microsoft YaHei UI` / `Consolas` 字体体系，全面使用 `GroupBox::fill()`、`v_form()` / `field()` / `Label`、`NumberInput`（`108px`）、`DescriptionList`、`AlertDialog`（`ButtonVariant::Danger`）、`AreaChart`（平滑渐变速率曲线）、`Collapsible`（弹簧动画折叠）、`Pagination`、`Clipboard`、`Link`、`Button`、`Switch`、`Checkbox`、`TabBar::segmented`、`Progress`、`Tag::color(ColorName::...)`、`Empty`、`Alert`、`Separator`、`Scrollbar`、原生 `ContextMenuExt` + `PopupMenuItem`、`AllAssets` 完整 Lucide 图标集及 `EffectTransition` 动效（基准模式自动跳过）。多窗口快捷键监听器均按 `WindowId` 隔离，避免弹窗打开时主窗按 `Esc` 串窗关闭。
- **下载与任务列表**：HTTP/HTTPS、HLS/DASH、批量添加与去重、断点续传、暂停/恢复/重试/取消、批量操作、搜索/筛选/排序、万条虚拟列表；支持顶部单步快速添加栏（回车立即下载或唤起独立确认弹窗）、**全文正文搜索**（120 ms 防抖检索文章索引并标注紫色 `正文命中` 标签）、**原生 GPUI 拖拽排队排序**（`GripVertical` 把手与投放指示线）、官方矢量图标、行副标题文件大小展示、已完成任务一键定位文件（Windows 下 `explorer.exe /select` 精准选中成品文件，缺失时回退打开目录）、`Shift` 范围多选、原生分组右键菜单，以及快捷键（`Ctrl+B`、`Ctrl+L`、`Space`、`Delete`、`Esc`）。
- **任务高级操作**（宽屏右侧**浮岛化任务详情卡片**，展开时自动隐藏列表速度列）：精准定位文件、复制链接、载入当前信息、重命名、更新直链（暂停态）、优先级调整、排队任务置顶/上移/下移/置底、下载中单任务实时限速、已完成任务 SHA-256 校验（原生 `Clipboard` 复制），以及仅清理临时残留且保留成品文件的安全移除。
- **资源嗅探、探测与站点解析**：真实网页媒体嗅探（下载自动携带 Referer）、m3u8/mpd 直链入队、yt-dlp 单视频格式与播放列表探测（需本机可用 yt-dlp），以及 `站点解析`（复用 `dl_engine::site_adapt::inspect_site_url` 支持 Hugging Face / GitHub Releases / ModelScope / Bilibili 合集解析，自动带上校验和与镜像）。多页结果同时提供头部首屏可见的 `第 x/y 页` 翻页控件与底部带页码 `Pagination`，量词统一为“条”。
- **网络诊断、镜像测速与独立测速窗口**：默认不发起任何自动请求；支持按需检测出口 IP 与多源风险评估、12 项服务连通性（海外遵循代理、国内固定直连）、单项重测、按需并发测试 GitHub / Hugging Face 镜像延迟（按快到慢排序），以及从“下载带宽测速”卡片打开的**独立网速测试窗口**（`620×540`，支持 `自动优选` / `Cloudflare` / `CacheFly` 节点选择、实时 `MB/s` + `Mbps` 主读数、平滑 `AreaChart` 带宽曲线与 6 项指标，`Esc`/关窗自动取消测速）。
- **设置中心、局域网远程添加与日志入口**：默认目录、并发数、分片数、全局限速（界面统一为 `KB/s` 并兼容 SQLite `global_bps`）、代理模式（系统/直连/自定义，非自定义态禁用灰底清晰区分，禁用凭证）、媒体工具与画质、冲突策略、保留修改时间、全部下载完成后默认动作（`无操作` / `打开目录` / `休眠电脑` / `关闭电脑`，休眠与关机附 30 秒可取消倒计时）、主题、紧凑布局与独立弹窗/通知开关均持久化至独立 SQLite 并实时作用于引擎；高级页提供不含敏感头的 JSON 任务导出/导入，以及默认关闭的**局域网远程添加**（复用 `dl-remote`，端口 `9462`，随机 8 位 hex 配对令牌、支持重置令牌、SVG 二维码与 `Clipboard` 复制地址）；关于页提供原生 `Link` 仓库链接、`打开日志目录` 及按代理手动检查 GitHub 最新稳定版本。
- **独立原生弹窗（下载确认、下载进度、下载完成与网速测试）**：浏览器扩展推送任务时自动唤起独立**确认下载弹窗**（无需恢复或打开主窗口），支持文件名修改、`Enter` 提交（兼容 IME）、原生目录选择、按需 `探测大小`（文件大小 / MIME / 断点续传能力）、`稍后下载`（存为暂停态）与多批排队；任务启动后自动唤起独立**下载进度弹窗**（可在“设置 → 高级 → 桌面集成”中开关并持久化），展示实时进度条、原生 **`AreaChart` 实时速率曲线**、速度、ETA、8 线程分段进度条（`Collapsible` 弹簧折叠明细）、完成后动作（`无操作` / `打开目录` / `自动关闭` / `休眠电脑` / `关闭电脑`，电源动作带 30 秒可取消倒计时）、单任务实时限速、多任务切换及 `打开主界面` / 定位文件 / 暂停 / 恢复 / 取消 / 重试；任务完成后自动唤起独立**下载完成浮窗**（`540×292`，可开关 `gpui_popup_completed`，支持批量切换胶囊、`复制路径`、`定位文件`、`忽略此项`、`全部关闭`）；独立**下载带宽测速窗口**见上。关闭任何弹窗均不会退出后台程序。
- **浏览器扩展 HTTP 桥接**：默认关闭，按需在 `127.0.0.1:14371` 启动并持久化复用随机 UUID 配对令牌（支持 `重置令牌` 与 `启动时自动开启` 开关）；扩展弹窗（`extension/popup.html`）已提供配对令牌保存/清除入口；所有扩展写入批次均须经独立确认弹窗或扩展页人工确认，强制落盘到本地绝对目录并拒绝自定义代理与后处理指令；页面底部提供 `扩展包与安装指南` 卡片（`定位扩展包 / 目录`、`打开本地教程` 与在线安装文档 `Link`）。
- **跨平台桌面集成（托盘/关闭到托盘默认关闭并持久化；通知默认开启并持久化）**：原生文件/目录选择器（Windows 走 `rfd`，macOS/Linux 走 GPUI `prompt_for_paths` / `prompt_for_new_path`）、系统托盘（Windows）、关闭时隐藏到托盘（Windows）、隔离式开机自启（Windows `HKCU\...\Run\AnythingGPUIpreview`、macOS `~/Library/LaunchAgents/com.anythingdownloader.gpui-preview.plist`、Linux `$XDG_CONFIG_HOME/autostart/anything-downloader-gpui-preview.desktop`）、剪贴板链接建议（仅提示不自动下载）、Windows 任务栏进度（`ITaskbarList3` COM，区分正常/不确定/暂停与 0–100 桶去重）、下载完成/失败通知（`gpui_notify`；隐藏态在 Windows 走 `Shell_NotifyIconW` `NIF_INFO`、macOS 走 `osascript`、Linux 走 `notify-send`，前台非列表页走右下角应用内 Toast）、隐藏/最小化窗口自动降频（轮询降至 1 Hz、托盘保持 5 Hz）。macOS/Linux 代码路径已就绪并通过编译守卫与转义单测，实机运行待验证。
- **迁移、回退与签名更新暂存**：`src/migrate.rs` 已通过 CLI 暴露安全备份迁移与回退（`--migrate-from`、`--rollback-from`，数据目录被占用时返回退出码 `2` 并拒绝修改）；`src/updater.rs` 已打通官方签名清单 `latest.json` 查询（按代理、SemVer 比较、回退 GitHub Release API）、带进度下载暂存至 `updates/`、内置 minisign 公钥验签与版本绑定、损坏自动清理，以及验签通过后手动定位安装包（绝不静默覆盖安装）。完整 63 项命令 / 10 项事件 / 8 项插件对账与迁移手册见 [发布候选检查表](../docs/gpui/release-checklist.md)。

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

- 正式安装包分发链路（DMG/AppImage、代码签名/公证与生产 minisign 自动更新）尚未接入（正式版 `v0.8.3` 保持不变）；隔离版 Windows NSIS 预览安装器脚本（`scripts/gpui-installer.nsi`）已就绪并通过本地编译校验（未运行安装器）。
- 尚未完成 macOS / Linux 实机验证、多显示器/跨 DPI（100%–200%）及微软拼音 IME 候选窗动态验收（`qa_dynamic.py` 已覆盖 UTF-16 中文 `WM_CHAR` 过滤校验）。
- 同口径 Tauri `dl-app.exe` 与 GPUI 隔离对比及 GPUI **60 s × 3 轮** `10,000/32` 帧率长跑已完成（参见 [性能基准报告](../docs/gpui/perf-benchmark.md)）；硬件级 ETW/PresentMon GPU 呈现时间戳与输入到绘制延迟仍待按需补测。
- 末轮 4 项轻微 UI 细节、独立确认/进度弹窗、全面 UI/UX 精修、彻底的 `gpui-kit = "=1.2.0"` 迁移（含 `set_locale("zh-CN")` 内置中文语言包与 Toast 右下角状态栏上方定位）、多窗口 `Esc` 隔离修复、跨平台原生选择器/自启动/通知、签名更新暂存验签链路以及剩余核心业务能力均已实现并通过独立 UI 复核（本轮 7/7 全部通过、0 阻断，全套 26 张截图归档，见 [迁移记录](../docs/gpui/status.md)）。
- 已知轻微非阻塞建议：长路径在窄输入框末尾的水平裁切（可补悬浮 Tooltip）、设置页与弹窗页 `浏览...` 按钮图标风格统一、`08` 桌面集成开关流式列宽微调、全角冒号自然间距微调、`18` 空段轨道分隔对比度、`01` 宽屏进度列留白、`22` 重复链接按钮交互说明及系统自动隐藏滚动条可发现性。

## 打包与源码构建

在仓库根目录执行 `pwsh -File scripts/package-gpui.ps1`（已构建时可加 `-SkipBuild`，跳过安装器可加 `-SkipInstaller`，强制要求 `makensis.exe` 可加 `-RequireInstaller`）可在 `.smoke/dist/` 生成便携包、扩展包、`SHA256SUMS.txt`、预览清单 `gpui-preview-manifest.json`，并在本机存在 `makensis.exe` 时一并编译隔离版 Windows NSIS 预览安装器 `Anything-GPUI-v0.9.0-preview.1-windows-x64-setup.exe`（默认安装至 `%LOCALAPPDATA%\Programs\Anything Downloader GPUI Preview` 并使用独立卸载键 `AnythingGPUIpreview`，不与 `v0.8.3` 冲突，卸载不删除下载或 SQLite 数据目录）。

在 `native-ui` 目录使用 Rust 1.100.1 和 Windows MSVC 工具链（独立 `Cargo.lock` 仅用于该目录）：

```powershell
cargo +1.100.1 fmt --check
rustfmt +1.100.1 --edition 2024 --check src/shell.rs
cargo +1.100.1 clippy --release --locked --all-targets -- -D warnings
cargo +1.100.1 test --release --locked
cargo +1.100.1 build --release --locked
cargo +1.100.1 run --release --locked -- --count 10000 --active 32 --seed 42 --dark
```
