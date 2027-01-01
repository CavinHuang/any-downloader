# Anything Downloader v0.9.0-preview.1 发布候选检查表（D09）

> 本文件汇总 `docs/gpui/inventory.md` 中全部 **63 项命令**、**10 项事件** 与 **8 项 Tauri 插件**在 GPUI 预览端的对账状态，并提供 `v0.8.3` → `v0.9.0` 迁移/回退手册与正式切换门槛。
> **状态声明**：当前仍为独立预览渠道（`gpui-preview`），**未替换**正式版 `v0.8.3`，**未推送**或发布任何线上版本。

状态图例：
- `已实现`：已在 `native-ui/` 中接入真实引擎并有测试或冒烟证据。
- `原生替代`：已由 GPUI / OS 原生 API / 独立 Rust crate 替代 Tauri 实现。
- `延期/精简`：暂未独立实现（如多窗口形态合并至主窗、高级远程服务等），不影响核心下载闭环。
- `跨平台待验`：Windows 已有代码或验证，macOS arm64 / Linux x64 尚需原生实机验证。

---

## 1. 63 项命令对账清单

### 1.1 任务查询、生命周期与任务编辑（14 项）

| 原命令 | GPUI 状态 | 对应实现 / 说明 |
|---|---|---|
| `commands::list_tasks` | `已实现` | `service.rs` 快照拉取 + `list.rs` 万条虚拟列表 |
| `commands::tasks_updated_since` | `已实现` | `service.rs` 增量事件队列 + `Action::Resync` 滞后重同步 |
| `commands::get_task` | `已实现` | `service.rs` / `flows.rs` 详情视图 |
| `commands::add_task` | `已实现` | `flows.rs` 批量添加、去重、校验与 `Action::Add` |
| `commands::remove_task` | `已实现` | `ops.rs` 空闲态确认移除（仅清临时残留，保留成品） |
| `commands::retry_task` | `已实现` | `service.rs` `Action::Control` 失败/取消重试 |
| `commands::start_download` | `已实现` | `service.rs` `Action::Control` 启动/恢复 |
| `commands::pause_task` | `已实现` | `service.rs` `Action::Control` 暂停并保留断点 |
| `commands::move_to_queue` | `已实现` | `flows.rs` / `engine.rs` 队列状态与重排 |
| `commands::cancel_task` | `已实现` | `list.rs` / `flows.rs` 取消确认与状态落库 |
| `commands::set_priority` | `已实现` | `ops.rs` 高/普/低优先级按钮与当前项高亮 |
| `commands::rename_task` | `已实现` | `ops.rs` 暂停态重命名 + 防串任务检查 |
| `commands::update_task_url` | `已实现` | `ops.rs` 暂停态更新直链 + 防串任务检查 |
| `commands::compute_task_checksum` | `已实现` | `ops.rs` 完成后异步 SHA-256 计算与复制 |

### 1.2 队列调度、并发控制与导入导出（8 项）

| 原命令 | GPUI 状态 | 对应实现 / 说明 |
|---|---|---|
| `commands::queue_status` | `已实现` | `service.rs` 引擎队列调度与状态栏统计 |
| `commands::start_queue` | `已实现` | `service.rs` 后台自动调度与任务控制 |
| `commands::pause_queue` | `已实现` | `service.rs` 退出时协作暂停 `pause_all`；GUI 批量暂停 |
| `commands::reorder_queue` | `已实现` | `ops.rs` + `list.rs` 原生 GPUI 拖拽排队行排序（含 `GripVertical` 把手与投放指示线）+ 置顶/上移/下移/置底；经逆序 `reorder_queue(id, "top")` 绕开 `dl-engine` `"up"`/`"down"` 交换分支已有 Bug（未改 `crates/dl-*`） |
| `commands::set_max_concurrent` | `已实现` | `prefs.rs` 设置页持久化并实时生效 |
| `commands::default_download_dir` | `已实现` | `service.rs` 隔离默认目录 + `desktop.rs` 原生目录选择 |
| `commands::export_tasks` | `已实现` | `migrate.rs` + `prefs.rs` 高级页（不含 Cookie/令牌/请求头） |
| `commands::import_tasks` | `已实现` | `migrate.rs` + `prefs.rs` 高级页（默认暂停态导入、校验路径/协议） |

### 1.3 独立进度窗与完成弹窗（7 项）

| 原命令 | GPUI 状态 | 对应实现 / 说明 |
|---|---|---|
| `progress::show_progress` | `已实现` | `popups.rs` 独立下载进度弹窗（`640×560`，含平滑矢量实时速率曲线与完成后动作，支持从浮岛详情卡片手动打开） |
| `progress::progress_targets` | `已实现` | `popups.rs` `ProgressTargets` 多任务切换标签与终态保持 |
| `progress::progress_snapshot` | `已实现` | `service.rs` 合并快照与实时速度/字节统计 |
| `progress::set_progress_rate` | `已实现` | `ops.rs` 下载中单任务实时限速 + `prefs.rs` 全局限速（`KB/s`） |
| `progress::set_progress_completion` | `已实现` | `popups.rs` + `desktop.rs` + `prefs.rs` 已支持 `无操作` / `打开目录` / `自动关闭` / `休眠电脑` / `关闭电脑`（休眠/关机仅在所有未完成任务结束后触发，附 30 秒可取消倒计时与 `ANYTHING_GPUI_DRY_RUN_POWER` 测试安全阀） |
| `completed::completed_files` | `已实现` | `completed_popup.rs` 独立完成浮窗 + 主窗完成筛选 |
| `completed::dismiss_completed` | `已实现` | `completed_popup.rs` 独立完成浮窗（`540×292`，多文件切换胶囊、`复制路径`、`定位文件`、`忽略此项`、`全部关闭`、`Esc` 与删除任务联动关闭） |

### 1.4 URL 探测、媒体/站点解析、镜像与页面嗅探（6 项）

| 原命令 | GPUI 状态 | 对应实现 / 说明 |
|---|---|---|
| `commands::probe_url` | `已实现` | `flows.rs` 链接校验与引擎自动探测 |
| `commands::inspect_media_url` | `已实现` | `capture.rs` yt-dlp 视频格式与播放列表探测（需本机工具） |
| `commands::inspect_site_url` | `已实现` | `capture.rs` `站点解析` 复用 `dl_engine::site_adapt::inspect_site_url`（支持 HF/GitHub Releases/ModelScope/Bilibili 合集，自动带校验和/镜像与 `Pagination` 分页） |
| `commands::probe_site_mirrors` | `已实现` | `net.rs` 第 4 张卡片按需并发测速并按快到慢排序（GitHub / Hugging Face 镜像延迟） |
| `commands::sniff_page_url` | `已实现` | `capture.rs` 真实网页嗅探（中文化类型/来源、携带 Referer） |
| `commands::search_content` | `已实现` | `shell.rs` + `list.rs` 120 ms 防抖异步调用 `engine.search_content` 检索文章正文，命中项展示紫色 `正文命中` 标签与统计文案 |

### 1.5 浏览器下载确认、扩展管理与桥接通信（11 项）

| 原命令 | GPUI 状态 | 对应实现 / 说明 |
|---|---|---|
| `browser_download::request_download` | `已实现` | `bridge.rs` 经 `dl-ipc` 确认回调入队 |
| `browser_download::pending_browser_download` | `已实现` | `bridge.rs` 待确认批次卡片展示文件名与来源主机 |
| `browser_download::probe_pending_download` | `已实现` | `bridge.rs` + `popups.rs` 独立确认弹窗按需 `探测大小`（仅返回大小/MIME/续传标志） |
| `browser_download::resolve_browser_download` | `已实现` | `bridge.rs` 人工确认写入/拒绝（强锁本地目录、禁代理/后处理） |
| `commands::extension_bundle` | `已实现` | `scripts/package-gpui.ps1` 同步打包 `anything-downloader-extension.zip` |
| `commands::open_extension_dir` | `已实现` | `bridge.rs` 扩展页底部 `扩展包与安装指南` → `定位扩展包 / 目录`（优先定位同目录 `anything-downloader-extension.zip`，否则打开 `extension/`） |
| `commands::open_extension_doc` | `已实现` / `原生替代` | `bridge.rs` `打开本地教程`（优先 `docs/EXTENSION-INSTALL.md`，回退 `README.md`）+ 原生 `Link` 在线安装文档 |
| `commands::nm_registered` | `原生替代` | Windows 预览版刻意禁用 NM 回退与全局注册，仅走 HTTP 桥 |
| `commands::extension_bridge_status` | `已实现` | `bridge.rs` 按需启停、状态与脱敏 UUID 配对令牌 |
| `commands::extension_bridge_clear` | `已实现` | `bridge.rs` 清空嗅探列表（空态自动隐藏按钮） |
| `commands::extension_bridge_download` | `已实现` | `bridge.rs` 嗅探条目带白名单请求头入队 |

### 1.6 设置、网络诊断、测速与远程访问（9 项）

| 原命令 | GPUI 状态 | 对应实现 / 说明 |
|---|---|---|
| `commands::get_settings` | `已实现` | `prefs.rs` 启动异步加载全部 15 项设置 |
| `commands::set_setting` | `已实现` | `prefs.rs` 校验并持久化至 SQLite，实时作用于引擎 |
| `commands::get_system_proxy` | `已实现` | `net.rs` 诊断页展示脱敏系统代理状态 |
| `commands::detect_network_ip` | `已实现` | `net.rs` 手动触发出口/直连/DNS/IPv6 与多源风险评估 |
| `commands::test_service` | `已实现` | `net.rs` 12 项服务单项/批量检测（国内固定直连） |
| `commands::run_speed_test` | `已实现` | `speed_popup.rs` + `net.rs` 独立网速测试窗口（`620×540`，节点分段标签、实时 `MB/s` + `Mbps` 主读数、平滑 `AreaChart` 带宽曲线与 6 项指标） |
| `commands::cancel_speed_test` | `已实现` | `net.rs` `CancellationToken` 取消 + `Drop` 自动清理 |
| `commands::remote_status` | `已实现` | `remote.rs` 复用 `dl-remote` 展示运行态、端口、8 位 hex 配对令牌、局域网地址及 SVG 二维码（设置 → 高级） |
| `commands::set_remote_enabled` | `已实现` | `remote.rs` 默认关闭，按需启停、持久化 `remote_enabled`/`remote_port`/`remote_token`，支持重置令牌并随 `Drop` 关闭 |

### 1.7 本地文件/目录打开、自启动与系统更新（8 项）

| 原命令 | GPUI 状态 | 对应实现 / 说明 |
|---|---|---|
| `commands::reveal_task` | `已实现` | `desktop.rs` / `ops.rs` / `popups.rs` Windows 下 `explorer.exe /select` 精准定位成品文件（校验路径防穿越，缺失时回退打开目录） |
| `commands::open_task` | `延期/精简` | 默认只打开所在目录避免误执行未知下载文件 |
| `commands::open_logs_dir` | `已实现` | `prefs.rs` 关于页 `打开日志目录` 按钮直接打开本次运行日志目录 |
| `commands::open_external_url` | `原生替代` | `prefs.rs` 关于页采用原生 `Link` 组件跳转仓库地址 |
| `commands::get_autostart` | `原生替代` / `跨平台待验` | `desktop.rs` 隔离自启（Windows `AnythingGPUIpreview` / macOS LaunchAgent plist / Linux XDG desktop） |
| `commands::set_autostart` | `原生替代` / `跨平台待验` | 同上，默认关闭、手动开启（含 XML / XDG `Exec` 转义与单测） |
| `commands::check_app_update` | `已实现` | `updater.rs` + `prefs.rs` 关于页按代理优先查询官方签名清单 `latest.json` 并回退 GitHub Release API（SemVer 比较） |
| `commands::install_app_update` | `已实现`（暂存验签） | `updater.rs` + `prefs.rs` 带进度下载暂存至 `updates/`、内置 minisign 验签与版本绑定、验签后手动定位安装包（静默覆盖安装延期至正式渠道） |

---

## 2. 10 项事件对账

| 原事件 | GPUI 状态 | 替代机制 |
|---|---|---|
| `engine-event` | `已实现` | `service.rs` 广播订阅、按 ID 合并、终态保活、100 ms / 隐藏 1 Hz 轮询 |
| `clipboard-url` | `已实现` | `desktop.rs` 可选剪贴板建议（仅提示不自动下载） |
| `browser-sniff-event` | `已实现` | `bridge.rs` 按需刷新嗅探队列（防背景风暴） |
| `download-pending` | `已实现` | `bridge.rs` `UiTx` 异步推送待确认批次并提示状态栏 |
| `downloads-submitted` | `已实现` | `bridge.rs` 确认写入后 `resync()` 与状态反馈 |
| `download-dismiss` | `已实现` | `popups.rs` 独立确认弹窗取消 / `Esc` / 关窗自动拒绝当前批次 |
| `progress-targets` | `已实现` | `popups.rs` 独立进度弹窗 `ProgressTargets` 实时同步 |
| `completed-files-changed` | `原生替代` | 列表/完成页状态驱动 |
| `app-update-progress` | `已实现` | `updater.rs` `download_and_verify_staging_with_progress` 经 `UiTx` 实时更新关于页进度条 |
| `net-speed-progress` | `已实现` | `net.rs` 经 `UiTx` 推送实时测速进度 |

---

## 3. 8 项 Tauri 插件替代方案

| 原 Tauri 插件 | GPUI 替代实现 | 状态 |
|---|---|---|
| `tauri_plugin_notification` | 隐藏态 Windows `Shell_NotifyIconW`（`NIF_INFO`）/ macOS `osascript` / Linux `notify-send` + 前台右下角应用内 Toast + `gpui_notify` 开关 | `已实现` / `跨平台待验` |
| `tauri_plugin_opener` | `open = "5"`（仅在 `spawn_blocking` 中打开本地目录；Linux 定位文件优先 `dbus-send`） | `已实现` / `跨平台待验` |
| `tauri_plugin_dialog` | Windows `rfd = "=0.16.0"` + macOS/Linux GPUI `prompt_for_paths` / `prompt_for_new_path` | `已实现` / `跨平台待验` |
| `tauri_plugin_clipboard_manager` | GPUI 内置 `cx.read_from_clipboard` / `write_to_clipboard` | `已实现` |
| `tauri_plugin_updater` | `minisign-verify = "0.2.5"` + `updater.rs`（`latest.json` 清单解析、带进度暂存下载、验签与损坏清理） | `已实现`（暂存验签） |
| `tauri_plugin_process` | `cx.quit()` + `Service::drop` 协作暂停与落盘 | `已实现` |
| `tauri_plugin_autostart` | Windows `winreg`（`AnythingGPUIpreview`）/ macOS LaunchAgent plist / Linux XDG autostart `.desktop` | `原生替代` / `跨平台待验` |
| `tauri_plugin_single_instance` | `std::fs::File::try_lock` 数据目录 `.lock` 独占锁 | `已实现` |

> **Windows 体验补充**：已接入原生 `ITaskbarList3` COM 任务栏进度条（`desktop.rs`，正常/不确定/暂停状态与 0–100 桶去重），并修复多窗口 `cx.observe_keystrokes` 全局监听导致的 `Esc` 串窗关闭缺陷（按 `WindowId` 隔离）。

---

## 4. `v0.8.3` → `v0.9.0` 安全迁移与回退手册

> **严禁**两个引擎同时打开同一份 `tasks.sqlite`；执行迁移前必须先完全退出旧版与预览版客户端。

### 4.1 SQLite 备份迁移（CLI）

```powershell
# 1. 查看版本确认程序正常
.\anything-native-preview.exe --version

# 2. 从 v0.8.x 库只读拷贝校验并迁移到预览目录（自动先备份旧预览库至 backups/）
$env:ANYTHING_GPUI_ROOT = "$env:LOCALAPPDATA\Anything-GPUI-Preview"
.\anything-native-preview.exe --migrate-from "$env:APPDATA\anything-downloader\tasks.sqlite"
```

输出 `migrated_tasks=<N> backup=<BACKUP_PATH>`；若任一实例正在运行，返回退出码 `2` 并拒绝修改数据库。源数据库全程只读拷贝，不被写入。

### 4.2 回退恢复（CLI）

```powershell
# 退出 GPUI 预览版后，恢复到迁移前自动备份的数据库
.\anything-native-preview.exe --rollback-from "<BACKUP_PATH>"
```

若要完全退回 `v0.8.3`，直接继续使用原有 Tauri 正式版即可；预览版的配置、数据库、自启项（`AnythingGPUIpreview`）和扩展桥接令牌完全独立，不会影响正式版。

### 4.3 跨版本无敏感信息导出/导入（GUI）

设置 → 高级 → **任务备份与导入导出**：导出仅包含 `url` / `dir` / `filename` / `kind`（不含 Cookie、Authorization、令牌），导入默认以暂停态写入并校验协议与目录路径。

---

## 5. 正式切换前仍须满足的门槛（阻塞项诚实清单）

1. **跨平台原生验收**：三平台 `GPUI Preview CI`（最新 [`#53061157086`](https://github.com/CavinHuang/any-downloader/actions/runs/53061157086)，提交 `bf735f1`）已在 `windows-latest`（含 NSIS 安装器 `*-setup.exe`）、`macos-latest`（arm64）与 `ubuntu-22.04`（x64）全部通过 `fmt`、`clippy -D warnings`、`test --release --locked`（各 `60/60`）、`build --release --locked` 及产物上传（`anything-gpui-windows-x64`、`anything-gpui-macos-arm64`、`anything-gpui-linux-x64`）；macOS arm64 与 Linux x64（X11/Wayland）的实机 GUI 窗口、文件对话框、自启动、通知与中文 IME 交互验收仍待实机执行。
2. **多 DPI / 输入法 / 真实交互全覆盖**：本机仅验证 125% DPI（含 `860×540`、`1080×720`、`1440×900`、`1350×900`）与 `WM_CHAR` 中文过滤；100%/150%/200% 缩放、跨屏移动与微软拼音 IME 候选窗需人工复核。
3. **同口径性能决策（C02，已完成隔离对比）**：已通过 `ANYTHING_DL_ISOLATED=1` 完成 Windows 11 / 125% DPI 下 Tauri `dl-app.exe` 与 GPUI 真实 0 / 100 / 10,000 SQLite 同口径整棵进程树对比及 GPUI `10,000/32` 60 s × 3 轮长跑（详见 [性能基准报告](perf-benchmark.md)）。可选补测项仅余硬件级 ETW/PresentMon GPU 呈现时间戳、Input-to-Photon 延迟及跨平台实机性能。
4. **签名与安装器渠道（D08）**：隔离版 Windows NSIS 预览安装器脚本（`scripts/gpui-installer.nsi`）已集成至 `scripts/package-gpui.ps1` 与 `.github/workflows/gpui-ci.yml`（Windows CI 自动 `choco install nsis` 并以 `-RequireInstaller` 产出 `*-setup.exe`，本机 NSIS v3.13 已编译校验且未执行安装器）；正式 DMG/AppImage、代码签名/公证以及生产 minisign 私钥发布链路仍需在切换正式渠道前单独配置。
5. **延期项已全部纳入（待最终发布决策）**：关机/休眠电源动作、拖拽队列排序、独立完成浮窗、全文正文检索以及独立网速测试窗口均已在本轮完成实现与验证；仅余何时创建 PR 合并 `main` 与正式切换渠道的产品决策。
