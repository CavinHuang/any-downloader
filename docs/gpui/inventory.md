# Any-Downloader Tauri 现有架构盘点与 GPUI 迁移边界（D00）

> 文档路径：`docs/gpui/inventory.md`
> 任务编号：D00（状态：开发交接盘点稿，**未签署验收**）
> 盘点依据：当前工作区提供的源码摘录与文件清单（`src-tauri/src/*`、`crates/*/Cargo.toml`、`ui/src/*`）。凡未在既有源码证据中直接确认的内部实现、字段协议、配置路径或平台分支，均明确标注为**待查**。
> 迁移总原则：保持 Tauri 端可构建可运行直至迁移决策完成；绘制与输入留在 UI 线程，磁盘、探测、媒体处理与网络 I/O 全部异步下沉；沿用现有品牌与用户术语；每批开发前先核查上游变更（尤其是并行维护的 Windows 修复）。

---

## 1. 盘点总览与分层边界

| 层次 | 现有路径 | 数量/规模 | 迁移策略（复用 / 重写边界） | 关联任务 | 主要风险 |
| --- | --- | --- | --- | --- | --- |
| 核心引擎与基础库 | `crates/dl-*` | 16 个 crate | **直接复用为主**：保持无 Tauri、无 UI 依赖；仅按需补齐可观测性、取消语义与隔离参数 | D03–D08 | 若部分 crate 隐式耦合当前工作目录、全局单例或未处理 Windows 子进程标志，需在上游核查（待查） |
| Tauri 应用胶水层 | `src-tauri/src/*.rs` | 10 个模块、63 个命令、10 个已知事件 | **拆分抽取 + 适配重写**：剥离业务编排至不依赖 Tauri 的应用服务层（复用），将窗口/托盘/插件/事件桥接留在原 Tauri 壳内，在 GPUI 端重写宿主适配 | D03–D08 | `commands.rs`、`browser_download.rs`、`ytdlp_update.rs` 等直接持有 `AppHandle`/`Window`，拆分时易遗漏事件广播或状态锁语义 |
| 前端多窗口 UI 层 | `ui/src/**/*` | 33 个文件（4 个窗口入口） | **全部以 GPUI Kit 重写**：参考现有交互流程、文案（`i18n.ts`）、主题（`theme.ts`）、格式化（`format.ts`/`fileTypes.ts`/`eta.ts`/`urlDetect.ts`） | D01–D07 | 虚拟列表性能、高频事件合帧、中文 IME、多窗口协同及样式一致性 |
| 桌面运行时与插件 | `src-tauri/src/main.rs`、8 个 Tauri 插件 | 8 插件 + 托盘 + 后台协程 | **在 GPUI 侧以原生 Rust crate / OS API 重写**，并严格区分预览版与正式版注册 | D01、D07、D08 | 与 Tauri 现版并存时的单实例锁、命名管道、开机自启、Native Messaging 及升级通道冲突 |

---

## 2. Tauri 命令全量盘点（`tauri::generate_handler!` 共 63 项）

以下按功能域分组列出 `src-tauri/src/main.rs` 中 `tauri::generate_handler!` 注册的全部 **63** 个命令完整名称（无遗漏），并注明现有路径、复用与重写边界、后续任务编号与风险。

### 2.1 任务查询、生命周期与任务编辑（14 项）

| 命令完整名称 | 现有路径（后端 / 前端） | 复用与重写边界 | 后续任务 | 风险与待查项 |
| --- | --- | --- | --- | --- |
| `commands::list_tasks` | `src-tauri/src/commands.rs`；`ui/src/api.ts`、`ui/src/store.ts` | 复用 `dl-engine`/`dl-persist` 查询，抽取至应用服务快照接口；GPUI 列表与状态树重写 | D02、D03 | 大任务量下全量拉取耗时与序列化开销；排序/筛选下沉位置待查 |
| `commands::tasks_updated_since` | `src-tauri/src/commands.rs`；`ui/src/api.ts`、`ui/src/store.ts` | 复用增量查询逻辑作为 D03 断线重同步底座；GPUI 增量合入逻辑重写 | D02、D03 | 时间戳/单调版本号语义与时钟回拨边界待查 |
| `commands::get_task` | `src-tauri/src/commands.rs`；`ui/src/components/DetailDrawer.tsx` | 复用单任务与分段状态读取至应用服务；详情抽屉 UI 重写 | D03、D05 | 高频查询分段进度是否造成锁竞争待查 |
| `commands::add_task` | `src-tauri/src/commands.rs`；`ui/src/components/AddDialog.tsx` | 复用 `dl-engine` 入队、`dl-filename` 命名与 `commands::download_options` 装配；新增/快速粘贴/批量添加 UI 重写 | D03、D04 | 重名冲突策略、参数校验、目录创建失败回滚语义待查 |
| `commands::remove_task` | `src-tauri/src/commands.rs`；`ui/src/App.tsx`；`ui/src/components/DetailDrawer.tsx` | 复用引擎与持久层删除任务记录（仅含 `id` 参数，保留已下载文件）；删除确认交互与批量操作重写 | D03、D04 | 删除进行中任务的取消竞态（保留已下载文件，不涉及删除文件占用锁） |
| `commands::retry_task` | `src-tauri/src/commands.rs`；`ui/src/components/TaskRow.tsx`、`DetailDrawer.tsx` | 复用引擎重试逻辑至应用服务；失败原因展示与恢复交互重写 | D04、D05 | 重试时是否重置分段/校验状态及链接过期提示待查 |
| `commands::start_download` | `src-tauri/src/commands.rs`；`ui/src/components/TaskRow.tsx` | 复用 `dl-engine` 启动/恢复逻辑至应用服务；操作按钮与批量操作重写 | D03、D04 | 与队列并发上限、限速配置的交互规则待查 |
| `commands::pause_task` | `src-tauri/src/commands.rs`；`ui/src/components/TaskRow.tsx` | 复用引擎暂停与断点落盘（`dl-journal`）；UI 状态反馈重写 | D03、D04 | 暂停异步收敛期间 UI 误判状态或终态事件丢失风险 |
| `commands::move_to_queue` | `src-tauri/src/commands.rs`；`ui/src/App.tsx`；`ui/src/components/DetailDrawer.tsx`；`ui/src/components/TaskRow.tsx` | 复用引擎移入等待队列逻辑至应用服务；队列视图交互重写 | D04 | 任务从运行/失败/暂停移入队列时的状态机合法性待查 |
| `commands::cancel_task` | `src-tauri/src/commands.rs`；`ui/src/components/TaskRow.tsx` | 复用引擎取消与临时文件清理至应用服务；确认与反馈 UI 重写 | D03、D04 | 取消子进程（yt-dlp/ffmpeg）防僵尸进程及句柄释放风险 |
| `commands::set_priority` | `src-tauri/src/commands.rs`；`ui/src/components/DetailDrawer.tsx` | 复用引擎优先级调整与持久化至应用服务；优先级控件重写 | D04 | 优先级枚举范围及对已运行任务是否抢占待查 |
| `commands::rename_task` | `src-tauri/src/commands.rs`；`ui/src/components/DetailDrawer.tsx`（待查） | 复用 `dl-filename`/`dl-io` 重命名逻辑至应用服务；内联编辑 UI 重写 | D04、D05 | 下载中重命名锁冲突、Windows 非法字符与保留名校验 |
| `commands::update_task_url` | `src-tauri/src/commands.rs`；`ui/src/components/DetailDrawer.tsx`（待查） | 复用链接更新与鉴权/头重置逻辑至应用服务；修改链接弹窗重写 | D05 | 修改链接后 ETag/分片校验一致性与续传风险（待查） |
| `commands::compute_task_checksum` | `src-tauri/src/commands.rs`；`ui/src/components/DetailDrawer.tsx`（待查） | 复用校验算法至应用服务异步后台任务；校验结果展示重写 | D05 | 大文件哈希计算不得阻塞 UI 线程，须支持取消与进度/错误反馈 |

### 2.2 队列调度、并发控制与导入导出（8 项）

| 命令完整名称 | 现有路径（后端 / 前端） | 复用与重写边界 | 后续任务 | 风险与待查项 |
| --- | --- | --- | --- | --- |
| `commands::queue_status` | `src-tauri/src/commands.rs`；`ui/src/store.ts`（待查） | 复用引擎队列状态查询至应用服务；状态栏/队列控件重写 | D03、D04 | 与 `engine-event` 推送状态的一致性待查 |
| `commands::start_queue` | `src-tauri/src/commands.rs`；`ui/src/App.tsx`（待查） | 复用队列启动调度至应用服务；控制按钮重写 | D04 | 与计划任务 `schedule.rs` 的启停冲突待查 |
| `commands::pause_queue` | `src-tauri/src/commands.rs`；`ui/src/App.tsx`（待查） | 复用队列暂停至应用服务；控制按钮重写 | D04 | 是否暂停已手动启动的直连任务语义待查 |
| `commands::reorder_queue` | `src-tauri/src/commands.rs`；`ui/src/components/TransferPanel.tsx`（待查） | 复用队列重排与持久化至应用服务；GPUI 拖拽排序交互重写 | D04 | 虚拟列表下的拖拽命中、滚动跟随与并发重排一致性 |
| `commands::set_max_concurrent` | `src-tauri/src/commands.rs`；`ui/src/components/SettingsDialog.tsx` | 复用引擎并发上限更新与持久化至应用服务；设置项 UI 重写 | D04、D06 | 下调并发数时是否立即暂停超额运行任务待查 |
| `commands::default_download_dir` | `src-tauri/src/commands.rs`；`ui/src/components/AddDialog.tsx`、`SettingsDialog.tsx` | 复用默认目录解析逻辑（剥离 Tauri path resolver 若有，待查）至应用服务；路径选择器重写 | D04、D06 | 各 OS 系统下载目录回退及隔离运行参数覆盖支持（D01/D03） |
| `commands::export_tasks` | `src-tauri/src/commands.rs`；`ui/src/api.ts`（待查 UI 入口） | 复用序列化导出逻辑至应用服务；原生保存对话框在 GPUI 侧重写 | D04 | 导出格式（JSON/TXT 及敏感鉴权头脱敏与否）待查 |
| `commands::import_tasks` | `src-tauri/src/commands.rs`；`ui/src/api.ts`（待查 UI 入口） | 复用反序列化导入与去重逻辑至应用服务；原生打开对话框与批量导入预览重写 | D04 | 大批量导入阻塞、损坏文件容错及旧版本格式兼容待查 |

### 2.3 独立进度窗与完成弹窗（7 项）

| 命令完整名称 | 现有路径（后端 / 前端） | 复用与重写边界 | 后续任务 | 风险与待查项 |
| --- | --- | --- | --- | --- |
| `progress::show_progress` | `src-tauri/src/progress.rs`；`ui/src/download-progress.tsx`、`ui/src/progress.css` | 剥离目标任务登记逻辑至应用服务；多窗口拉起/置顶/展示在 GPUI 侧重写 | D05、D07 | GPUI 多窗口焦点管理、隐藏主窗时独立进度窗存活策略 |
| `progress::progress_targets` | `src-tauri/src/progress.rs`；`ui/src/download-progress.tsx` | 复用目标任务 ID 列表状态至应用服务；前端监听逻辑重写 | D05 | 多任务同时展示与单任务关闭后的目标切换规则待查 |
| `progress::progress_snapshot` | `src-tauri/src/progress.rs`；`ui/src/download-progress.tsx` | 复用快照拼装（速度、分片、ETA 等，细节待查）至应用服务；GPUI 渲染重写 | D05 | 高频快照拉取应与统一事件订阅合并，避免重复轮询 |
| `progress::set_progress_rate` | `src-tauri/src/progress.rs`；`ui/src/download-progress.tsx` | 复用 `dl-throttle` 单任务/全局限速设置至应用服务；速率输入控件重写 | D04、D05 | 速率单位换算及与全局限速叠加规则待查 |
| `progress::set_progress_completion` | `src-tauri/src/progress.rs`、`src-tauri/src/power.rs`；`ui/src/download-progress.tsx` | 复用完成后动作登记逻辑至应用服务与 `power` 模块；下拉选项 UI 重写 | D05、D07 | 关机/休眠/退出等系统级动作权限、倒计时取消与跨平台差异 |
| `completed::completed_files` | `src-tauri/src/completed.rs`；`ui/src/download-complete.tsx`、`ui/src/complete.css` | 复用待展示已完成记录队列至应用服务；完成弹窗视图在 GPUI 侧重写 | D05、D07 | 多文件连续完成时的去重、聚合与内存上限控制待查 |
| `completed::dismiss_completed` | `src-tauri/src/completed.rs`；`ui/src/download-complete.tsx` | 复用关闭/清空完成记录状态至应用服务；窗口关闭与交互重写 | D05、D07 | 批量忽略与单条忽略语义、窗口销毁与复用策略待查 |

### 2.4 URL 探测、媒体/站点解析、镜像与页面嗅探（6 项）

| 命令完整名称 | 现有路径（后端 / 前端） | 复用与重写边界 | 后续任务 | 风险与待查项 |
| --- | --- | --- | --- | --- |
| `commands::probe_url` | `src-tauri/src/commands.rs`；`ui/src/components/AddDialog.tsx`、`ui/src/utils/urlDetect.ts` | 复用 `dl-net`/`dl-filename` 探测逻辑至应用服务异步调用；探测结果表单回填在 GPUI 重写 | D04、D05 | 弱网/重定向/超时取消不得阻塞 UI；代理与站点规则须生效 |
| `commands::inspect_media_url` | `src-tauri/src/commands.rs`、`crates/dl-ytdlp`；`ui/src/components/AddDialog.tsx`（待查） | 复用 `dl-ytdlp` 媒体识别与格式列表解析；流选择（音视频/HLS/DASH/字幕等）UI 重写 | D05 | 依赖外部 `yt-dlp`/`ffmpeg` 二进制；Windows 必须带 `CREATE_NO_WINDOW` 防黑框 |
| `commands::inspect_site_url` | `src-tauri/src/commands.rs`；`ui/src/components/AddDialog.tsx`（待查） | 复用站点规则识别与链接提取至应用服务；结果交互重写 | D05、D06 | 具体支持的站点规则集与代理/Cookie 透传机制待查 |
| `commands::probe_site_mirrors` | `src-tauri/src/commands.rs`；`ui/src/components/AddDialog.tsx`（待查） | 复用镜像测速/可用性探测逻辑至应用服务；镜像选择 UI 重写 | D05 | 并发探测超时控制、取消清理与外部请求触发边界 |
| `commands::sniff_page_url` | `src-tauri/src/commands.rs`；`ui/src/components/SniffPanel.tsx` | 复用页面资源嗅探逻辑至应用服务；嗅探面板 UI 重写 | D05 | 复杂页面解析耗时、反爬/超时失败提示及内存占用待查 |
| `commands::search_content` | `src-tauri/src/commands.rs`；`ui/src/api.ts`（具体前端页面待查） | 复用后端搜索逻辑（具体搜索范围：任务/内容/站点资源待查）至应用服务；搜索 UI 重写 | D02、D05 | 实际职责未在源码摘录中展示，需在 D02/D05 前核实是否涉及外部网络请求（待查） |

### 2.5 浏览器下载确认、扩展管理与桥接通信（11 项）

| 命令完整名称 | 现有路径（后端 / 前端） | 复用与重写边界 | 后续任务 | 风险与待查项 |
| --- | --- | --- | --- | --- |
| `browser_download::request_download` | `src-tauri/src/browser_download.rs`；`ui/src/download-confirm.tsx` | 抽取待确认请求入队逻辑至应用服务；确认弹窗唤起与展示在 GPUI 重写 | D05、D07 | 与 IPC/扩展桥接并发投递时的去重与焦点抢占风险 |
| `browser_download::pending_browser_download` | `src-tauri/src/browser_download.rs`；`ui/src/components/BrowserDownloadDialog.tsx` | 复用待确认下载数据读取至应用服务；确认对话框 UI 重写 | D05 | 多条待确认下载排队/合并与超时释放机制待查 |
| `browser_download::probe_pending_download` | `src-tauri/src/browser_download.rs`；`ui/src/components/BrowserDownloadDialog.tsx` | 复用待确认项的文件大小/文件名探测（含 Cookie/Referer 透传，待查）；UI 展示重写 | D05 | 探测期间用户直接点“开始下载”或取消的竞态处理 |
| `browser_download::resolve_browser_download` | `src-tauri/src/browser_download.rs`；`ui/src/components/BrowserDownloadDialog.tsx` | 复用确认提交/拒绝并转为正式下载任务的逻辑；交互与反馈重写 | D05 | 提交后发出 `downloads-submitted` 的替代订阅机制与错误回滚 |
| `commands::extension_bundle` | `src-tauri/src/commands.rs`；`ui/src/components/ExtensionDialog.tsx` | 复用扩展包信息/路径生成逻辑（剥离 Tauri resource dir 依赖，待查）；引导弹窗 UI 重写 | D07 | 打包后资源目录在不同平台安装包内的相对路径一致性（D08） |
| `commands::open_extension_dir` | `src-tauri/src/commands.rs`；`ui/src/components/ExtensionDialog.tsx` | 替换 `tauri_plugin_opener` 为跨平台目录打开实现；按钮交互重写 | D07 | 目录不存在或权限受限时的错误提示 |
| `commands::open_extension_doc` | `src-tauri/src/commands.rs`；`ui/src/components/ExtensionDialog.tsx` | 替换 `tauri_plugin_opener` 为跨平台文件/链接打开实现；按钮交互重写 | D07 | 文档随包分发路径及多语言文档差异待查 |
| `commands::nm_registered` | `src-tauri/src/commands.rs`、`src-tauri/src/nm.rs`；`ui/src/components/ExtensionDialog.tsx` | 复用 `nm.rs` 检测逻辑，扩展支持预览/正式双通道区分；状态展示 UI 重写 | D07 | 预览版与 Tauri 正式版共享或覆盖同一 Native Messaging host 名称的风险 |
| `commands::extension_bridge_status` | `src-tauri/src/commands.rs`、`crates/dl-server`（待查）；`ui/src/components/SniffPanel.tsx`、`ExtensionDialog.tsx` | 复用扩展桥接服务状态查询至应用服务；状态指示 UI 重写 | D05、D07 | 桥接监听端口/鉴权令牌及与正式版端口冲突风险（待查） |
| `commands::extension_bridge_clear` | `src-tauri/src/commands.rs`；`ui/src/components/SniffPanel.tsx` | 复用桥接嗅探缓存清理至应用服务；操作按钮重写 | D05、D07 | 清理时与新到达 `browser-sniff-event` 的并发顺序 |
| `commands::extension_bridge_download` | `src-tauri/src/commands.rs`；`ui/src/components/SniffPanel.tsx` | 复用嗅探条目转入下载（含请求头/媒体参数，待查）至应用服务；UI 重写 | D05、D07 | 扩展捕获的临时签权 URL 过期与请求头敏感信息日志脱敏 |

### 2.6 设置、网络诊断、测速与远程访问（9 项）

| 命令完整名称 | 现有路径（后端 / 前端） | 复用与重写边界 | 后续任务 | 风险与待查项 |
| --- | --- | --- | --- | --- |
| `commands::get_settings` | `src-tauri/src/commands.rs`、`crates/dl-persist`；`ui/src/components/SettingsDialog.tsx` | 复用设置读取与默认值填充至应用服务；设置界面重写 | D03、D06 | 全量设置键清单、类型与迁移版本待查 |
| `commands::set_setting` | `src-tauri/src/commands.rs`、`crates/dl-persist`；`ui/src/components/SettingsDialog.tsx` | 复用设置写入及热更新联动（限速、代理、剪贴板监听、主题/语言等）；表单交互重写 | D03、D06 | 写入失败回滚、非法配置校验与运行时热生效范围待查 |
| `commands::get_system_proxy` | `src-tauri/src/commands.rs`、`crates/dl-net`（待查）；`ui/src/components/NetworkPanel.tsx`、`SettingsDialog.tsx` | 复用系统代理读取逻辑至应用服务；代理展示与站点规则 UI 重写 | D06 | Windows WinHTTP/注册表、macOS SystemConfiguration、Linux 环境变量差异待查 |
| `commands::detect_network_ip` | `src-tauri/src/commands.rs`；`ui/src/components/NetDiagPage.tsx`、`NetworkPanel.tsx` | 复用外网 IP/地理信息探测至应用服务；诊断页 UI 重写 | D06 | **强制约束**：外部检测必须手动触发，禁止启动自动发起；结果日志需注意隐私脱敏 |
| `commands::test_service` | `src-tauri/src/commands.rs`；`ui/src/components/NetDiagPage.tsx`、`ui/src/components/serviceIcons.ts` | 复用目标服务连通性检测至应用服务；服务卡片 UI 重写 | D06 | **强制约束**：外部检测必须手动触发；超时与取消控制须完善 |
| `commands::run_speed_test` | `src-tauri/src/commands.rs`；`ui/src/components/NetDiagPage.tsx`、`NetworkPanel.tsx`、`network.css` | 复用测速逻辑至应用服务，以通用订阅通道替代 `net-speed-progress` emit；测速曲线/仪表 UI 重写 | D06 | **强制约束**：外部测速须手动触发；高吞吐下进度事件限频，避免拖慢 UI |
| `commands::cancel_speed_test` | `src-tauri/src/commands.rs`；`ui/src/components/NetDiagPage.tsx` | 复用取消令牌停止测速至应用服务；取消按钮交互重写 | D06 | 取消后底层连接与临时缓冲及时释放，防止继续占带宽 |
| `commands::remote_status` | `src-tauri/src/commands.rs`、`crates/dl-remote`；`ui/src/components/SettingsDialog.tsx`（待查） | 复用 `dl-remote` 状态查询至应用服务；远程控制面板重写 | D06 | 返回的监听地址、Token/密钥须在日志脱敏与 UI 掩码显示 |
| `commands::set_remote_enabled` | `src-tauri/src/commands.rs`、`crates/dl-remote`；`ui/src/components/SettingsDialog.tsx`（待查） | 复用 `dl-remote` 启停与持久化至应用服务；开关与端口配置 UI 重写 | D06 | 绑定非回环地址时的安全提示、端口占用冲突及退出清理 |

### 2.7 本地文件/目录打开、自启动与系统更新（8 项）

| 命令完整名称 | 现有路径（后端 / 前端） | 复用与重写边界 | 后续任务 | 风险与待查项 |
| --- | --- | --- | --- | --- |
| `commands::reveal_task` | `src-tauri/src/commands.rs`；`ui/src/components/TaskRow.tsx`、`DetailDrawer.tsx` | 在 GPUI 侧重写跨平台“在文件管理器中定位并选中文件”（摆脱 `tauri_plugin_opener`） | D05 | Windows `explorer /select,` 路径转义与长路径问题；macOS Finder / Linux D-Bus FileManager1 差异 |
| `commands::open_task` | `src-tauri/src/commands.rs`；`ui/src/components/TaskRow.tsx`、`ui/src/download-complete.tsx` | 在 GPUI 侧重写系统默认程序打开文件（摆脱 `tauri_plugin_opener`） | D05、D07 | 未完成文件禁开校验、可执行文件安全提示（待查） |
| `commands::open_logs_dir` | `src-tauri/src/commands.rs`；`ui/src/components/SettingsDialog.tsx`（待查） | 复用日志目录路径解析，重写系统打开目录；设置页入口重写 | D01、D06 | GPUI 预览版隔离日志目录与正式版区分 |
| `commands::open_external_url` | `src-tauri/src/commands.rs`；`ui/src/api.ts`（多处） | 在 GPUI 侧重写系统默认浏览器打开外链（摆脱 `tauri_plugin_opener`） | D05、D06 | 须校验 URL scheme（仅允许 `http`/`https` 等白名单），防止命令/协议注入 |
| `commands::get_autostart` | `src-tauri/src/commands.rs`；`ui/src/components/SettingsDialog.tsx` | 摆脱 `tauri_plugin_autostart`，在 GPUI 侧重写跨平台自启查询 | D07 | 预览版与正式版注册键/LaunchAgent/desktop 文件隔离 |
| `commands::set_autostart` | `src-tauri/src/commands.rs`；`ui/src/components/SettingsDialog.tsx` | 摆脱 `tauri_plugin_autostart`，在 GPUI 侧重写跨平台自启写入与清理 | D07 | 静默启动参数传递、卸载时残留清理（D08） |
| `commands::check_app_update` | `src-tauri/src/commands.rs:1066`、`src-tauri/src/app_update.rs`；`ui/src/updater.ts` | 摆脱 `tauri_plugin_updater`，重写独立清单获取与版本比对（隔离渠道与测试密钥） | D08 | 与现有升级清单 JSON 格式兼容及外部检测手动触发策略（待查） |
| `commands::install_app_update` | `src-tauri/src/commands.rs`、`src-tauri/src/app_update.rs`；`ui/src/updater.ts` | 摆脱 `tauri_plugin_updater` / `tauri_plugin_process`，重写下载、签名校验、安装器拉起与退出重启 | D08 | 签名校验失败拦截、下载中取消、升级中断回退与数据库兼容性 |

---

## 3. 事件总线全量盘点

基于给定源码摘录，共确认 **10** 个后端向前端推送的 Tauri 事件；其余模块（如 `app_update.rs`、`ytdlp_update.rs`、`schedule.rs`、前端 `listen()` 监听清单）是否存在额外事件标为**待查**。

| 事件名 | 现有发送路径与行号 | 触发源与语义（未确认字段标待查） | 复用与重写边界 | 后续任务 | 风险与性能要求 |
| --- | --- | --- | --- | --- | --- |
| `engine-event` | `src-tauri/src/main.rs:305` | `dl-engine` 核心事件广播（任务新增/进度/速度/分片/状态变更/终态等，完整枚举待查） | 引擎事件生产复用；Tauri `emit` 替换为应用服务有界通道 + GPUI 订阅桥 | D02、D03 | **高频热路径**：须合并进度帧、只刷新变化行、**终态事件不可丢**、隐藏窗口降频、满队列背压后走快照重同步 |
| `clipboard-url` | `src-tauri/src/main.rs:265` | 后台剪贴板轮询检测到新 URL（依赖 `clipboard_monitor` 设置，载荷结构待查） | URL 识别逻辑参考 `ui/src/utils/urlDetect.ts` 与后端过滤；监听机制在 GPUI 侧重写 | D04、D07 | 防止重复弹窗与自写剪贴板回环；Wayland 后台读剪贴板受限 |
| `browser-sniff-event` | `src-tauri/src/main.rs:212` | 浏览器扩展/本地桥接上报嗅探到的媒体或下载条目（`item` 结构待查） | 桥接接收与存储复用；事件转发改走应用服务订阅 | D05、D07 | 页面大量请求时高频涌入，需去重、有界队列与列表虚拟化 |
| `download-pending` | `src-tauri/src/browser_download.rs:190` | 浏览器拦截到待用户确认的新下载请求，通知确认窗拉取列表 | 队列状态抽离至应用服务；GPUI 侧直接驱动确认窗口/视图刷新 | D05、D07 | 窗口未创建或被隐藏时的唤醒、焦点策略与事件丢失 |
| `downloads-submitted` | `src-tauri/src/browser_download.rs:391` | 浏览器确认弹窗提交下载后的结果通知（`result` 结构待查） | 提交结果通过应用服务事件/Future 返回主视图与确认视图 | D05 | 多窗口同步与错误反馈提示 |
| `download-dismiss` | `src-tauri/src/main.rs:370` | 通知确认窗/相关浮窗关闭或忽略当前下载（具体触发条件待查） | 改由 GPUI 窗口管理器/状态通道直接协调关闭 | D05、D07 | 触发源（托盘/窗口失焦/超时/取消）需核查源码确认（待查） |
| `progress-targets` | `src-tauri/src/progress.rs:122`、`142` | 独立进度窗监控目标任务集合变化 | 改由应用服务订阅通知 GPUI 进度窗更新 | D05 | 与主列表状态同步，避免目标任务删除后悬空引用 |
| `completed-files-changed` | `src-tauri/src/completed.rs:68`、`90` | 已完成文件提示列表新增或忽略变更 | 改由应用服务事件通知 GPUI 完成提示窗或系统通知 | D05、D07 | 批量并发完成时的通知风暴与节流 |
| `app-update-progress` | `src-tauri/src/commands.rs:1099-1100` | 应用更新包下载与安装进度（载荷结构待查） | 随 D08 自研更新器改为应用服务进度流 | D08 | 进度限频、取消更新与失败状态回传 |
| `net-speed-progress` | `src-tauri/src/commands.rs:1189` | 网络测速实时进度（`p` 结构待查） | 随应用服务测速模块改为有界订阅流 | D06 | 高频采样合帧，取消测速后立即停止推送 |

> 待查项：`src-tauri/src/ytdlp_update.rs` 持有 `AppHandle`（`ytdlp_update::spawn(handle.clone(), engine_bg.clone())`），其是否发出自定义 Tauri 事件或弹出系统通知需在 D05/D06 核查源码确认。

---

## 4. 入口、窗口与后台协程盘点

### 4.1 进程与 Crate 入口

| 入口类别 | 现有路径 | 当前职责 | 复用与重写边界 | 后续任务 | 风险与待查项 |
| --- | --- | --- | --- | --- | --- |
| Tauri 桌面主程序 | `src-tauri/src/main.rs` | GUI 入口（Windows 无控制台）、插件装配、状态初始化、后台任务拉起、托盘与窗口管理 | **保留原入口至迁移决策完成**；新建独立 GPUI Kit 二进制 crate（不改变原工作区默认构建） | D01、D03、D07、D09 | 依赖锁定与原工作区 `Cargo.toml` 默认成员隔离（D01） |
| CLI 工具入口 | `crates/dl-cli/Cargo.toml` | 命令行交互入口（是否兼任浏览器 Native Messaging Host 可执行文件待查） | **直接复用**；若兼任 NM Host，需核查与 GPUI 管道协议兼容性 | D07、D08 | 与 GUI 间 `dl-ipc` 协议版本、预览/正式管道隔离待查 |
| 本地扩展桥接/服务端 | `crates/dl-server/Cargo.toml` | 本地 HTTP/桥接服务（具体路由与端口管理待查） | **直接复用**至应用服务后台 Tokio 运行时 | D03、D05、D07 | 端口绑定冲突、CORS/鉴权校验及优雅关闭待查 |
| 远程访问服务 | `crates/dl-remote/Cargo.toml` | 远程 Web/API 控制服务（对应 `remote_status`/`set_remote_enabled`） | **直接复用**至应用服务后台 Tokio 运行时 | D03、D06 | 鉴权与敏感配置脱敏、外部暴露风险 |
| 本地测试服务器 | `crates/dl-testserver/Cargo.toml` | 集成测试用本地 HTTP 服务（支持断点/限速/错误注入等细节待查） | **直接复用**作为 D03 隔离本地 HTTP 下载验收底座 | D03 | 验证其覆盖范围（Range/重定向/慢速流/错误码）待查 |

### 4.2 前端多窗口入口（`ui/src/`）

| 窗口/入口 | 现有路径 | 对应后端模块与事件 | 复用与重写边界 | 后续任务 | 风险与待查项 |
| --- | --- | --- | --- | --- | --- |
| 主窗口 | `ui/src/main.tsx`、`ui/src/App.tsx`、`ui/src/store.ts`、`ui/src/api.ts`、`ui/src/styles.css` | `commands.rs`、`engine-event`、`clipboard-url`、`browser-sniff-event`、`net-speed-progress`、`app-update-progress` | **全量以 GPUI Kit 重写**；业务状态与命令通过 D03 应用服务桥接 | D01–D06 | 窗口配置（尺寸/最小宽高/装饰栏/关闭行为，在 `tauri.conf.json` 中待查） |
| 浏览器下载确认窗 | `ui/src/download-confirm.tsx`、`ui/src/components/BrowserDownloadDialog.tsx` | `browser_download.rs`、`download-pending`、`downloads-submitted`、`download-dismiss` | **以 GPUI 独立弹窗或模态窗重写** | D05、D07 | 后台静默时从托盘/浏览器拦截唤起至前台的跨平台置顶权限 |
| 独立进度窗 | `ui/src/download-progress.tsx`、`ui/src/progress.css` | `progress.rs`、`progress-targets` | **以 GPUI 独立窗口重写** | D05、D07 | 多窗口同时高帧率刷新对渲染预算的影响 |
| 下载完成提示窗 | `ui/src/download-complete.tsx`、`ui/src/complete.css` | `completed.rs`、`completed-files-changed` | **以 GPUI 独立浮窗或系统通知配合重写** | D05、D07 | 屏幕右下角定位、多屏 DPI 适配与免打扰行为待查 |

> 现有 `ui/src/` 其他辅助与组件文件映射：
> - 基础与主题/多语言：`ui/src/theme.ts`（D01/D06）、`ui/src/i18n.ts`（D06）、`ui/src/const.ts`（D01–D06）、`ui/src/toast.ts`（D01/D03）、`ui/src/useOverlay.ts`（D01/D04）、`ui/src/components/ErrorBoundary.tsx`（D01）、`ui/src/components/Icon.tsx`（D01/D02）、`ui/src/components/serviceIcons.ts`（D06）。
> - 列表与格式化工具：`ui/src/components/TransferPanel.tsx`、`ui/src/components/TaskRow.tsx`、`ui/src/format.ts`、`ui/src/fileTypes.ts`、`ui/src/utils/eta.ts`（D02/D04）、`ui/src/utils/urlDetect.ts`（D04/D05）。
> - 功能面板与弹窗：`ui/src/components/AddDialog.tsx`（D04/D05）、`ui/src/components/DetailDrawer.tsx`（D05）、`ui/src/components/SniffPanel.tsx`（D05）、`ui/src/components/ExtensionDialog.tsx`（D07）、`ui/src/components/SettingsDialog.tsx`、`ui/src/components/NetworkPanel.tsx`、`ui/src/components/NetDiagPage.tsx`、`ui/src/components/network.css`（D06）、`ui/src/updater.ts`（D08）。

### 4.3 后台常驻协程与服务（`src-tauri/src/main.rs`）

| 后台任务 | 现有路径与代码线索 | 职责 | 复用与重写边界 | 后续任务 | 风险与待查项 |
| --- | --- | --- | --- | --- | --- |
| 引擎事件转发循环 | `src-tauri/src/main.rs`（`emit("engine-event", &ev)`） | 订阅 `dl-engine` 事件流并向前端广播 | 替换为应用服务事件分发器（有界队列、合帧、终态保活） | D02、D03 | 退出时未取消协程或慢消费者阻塞引擎线程 |
| IPC 命名管道服务 | `src-tauri/src/main.rs`（`dl_ipc::resolve_pipe_name(None)`） | 监听本地管道接收 CLI / Native Messaging 请求 | 复用 `dl-ipc`，增加隔离/预览管道名参数 | D03、D07 | 预览版与现版同时运行时默认管道名冲突 |
| 浏览器嗅探事件转发 | `src-tauri/src/main.rs`（`emit("browser-sniff-event", &item)`） | 消费扩展桥接嗅探队列并通知前端 | 接入应用服务统一事件总线 | D05、D07 | 高频嗅探条目去重与缓存上限控制 |
| 剪贴板监听循环 | `src-tauri/src/main.rs`（读 `clipboard_monitor` 设置 + `clipboard().read_text()`） | 周期轮询剪贴板并识别可下载 URL | 剥离 `tauri_plugin_clipboard_manager`，改用跨平台剪贴板 crate/事件通知 | D04、D07 | 轮询频率能耗、非文本剪贴板异常、Wayland 权限限制与隐私提示 |
| yt-dlp 自动更新循环 | `src-tauri/src/ytdlp_update.rs`（`ytdlp_update::spawn`） | 维护/更新 yt-dlp 二进制（具体触发时机与通知方式待查） | 剥离 `AppHandle` 依赖，保留更新逻辑并对齐“外部检测手动/受控触发”策略 | D05、D06 | 启动时自动外连与 D06 外部检测约束是否冲突需核查（待查）；Windows 子进程无黑框 |
| 计划队列调度循环 | `src-tauri/src/schedule.rs`（`schedule::spawn(engine_bg)`） | 按计划时间启停队列（具体配置键待查） | **高度可复用**，直接迁入不依赖 Tauri 的应用服务后台 Tokio 运行时 | D03、D04、D06 | 时区/夏令时变更与睡眠唤醒后的触发准确性待查 |
| 电源与完成后操作服务 | `src-tauri/src/power.rs`（`app.manage(power::spawn(engine_bg))`） | 监听下载完成执行关机/休眠/退出及防休眠（细节待查） | 复用状态管理与调度，检查各平台系统命令无控制台与权限处理 | D07 | 误触发关机风险、防系统休眠（WakeLock）跨平台实现差异待查 |
| 系统托盘构建与事件 | `src-tauri/src/main.rs`（`TrayIconBuilder::with_id("main-tray")`） | 托盘图标、左键恢复主窗（`show_main`）、右键菜单（菜单项待查） | 在 GPUI 侧以跨平台托盘库重写 | D07 | Windows/macOS/Linux 托盘点击事件与图标格式（ICO/PNG/模板图标）差异 |
| 其他两处 `async_runtime::spawn` | `src-tauri/src/main.rs`（源码摘录开头两处未展开） | 推测用于引擎恢复/远程服务/桥接服务启动（**具体用途待查**） | D03 抽取应用服务前逐行核对并纳入统一生命周期与退出清理 | D03 | 遗漏初始化或退出清理导致后台端口/任务残留 |

---

## 5. Tauri 插件与框架托管能力盘点

| 插件 / 托管能力 | 现有配置位置（`src-tauri/src/main.rs`） | 用途 | GPUI 迁移重写方案边界 | 后续任务 | 风险与待查项 |
| --- | --- | --- | --- | --- | --- |
| `tauri_plugin_notification` | `.plugin(tauri_plugin_notification::init())` | 系统桌面通知（下载完成/失败等，具体调用点待查） | 替换为跨平台通知实现（Windows Toast / macOS UNUserNotificationCenter / Linux D-Bus） | D07 | Windows 需正确配置 AppUserModelID/快捷方式；macOS 需签名与授权 |
| `tauri_plugin_opener` | `.plugin(tauri_plugin_opener::init())` | 打开外链、打开文件、打开目录/定位文件 | 替换为跨平台原生打开封装（如 `open` crate + 平台定位文件 API） | D05、D06、D07 | 协议白名单安全校验与 Windows 路径引号/编码转义 |
| `tauri_plugin_dialog` | `.plugin(tauri_plugin_dialog::init())` | 原生目录选择、文件导入/导出保存弹窗 | 替换为跨平台原生文件对话框（如 GPUI 原生对话框 API 或 `rfd`） | D04、D06 | 不得阻塞 UI 渲染线程；macOS/Windows 模态父窗句柄绑定 |
| `tauri_plugin_clipboard_manager` | `.plugin(tauri_plugin_clipboard_manager::init())` | 剪贴板读写与后台 URL 监听 | 替换为 GPUI 剪贴板 API + 独立后台监听实现 | D04、D07 | Linux Wayland 焦点外读取限制；大文本剪贴板内存开销 |
| `tauri_plugin_updater` | `.plugin(tauri_plugin_updater::Builder::new().build())` | 拉取更新清单、验签、下载并安装升级 | 重写独立升级器（清单解析、公钥验签、隔离渠道、测试密钥） | D08 | 与现版签名算法/清单格式兼容、增量或整包替换原子性 |
| `tauri_plugin_process` | `.plugin(tauri_plugin_process::init())` | 进程退出与升级后重启（具体调用点待查） | 重写受控退出清理流程（先停引擎/落盘/关服务再退出或拉起新进程） | D01、D03、D08 | 强杀导致 SQLite/journal 损坏或子进程残留 |
| `tauri_plugin_autostart` | `.plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, ...))` | 跨平台开机自启读写 | 重写跨平台自启管理，显式区分预览版与正式版注册名 | D07 | 预览版覆盖正式版自启项；卸载后残留无效自启项 |
| `tauri_plugin_single_instance` | `.plugin(tauri_plugin_single_instance::init(\|app, _args, _cwd\| ...))` | 单实例互斥与二次启动唤起主窗/转发参数 | 重写单实例锁（结合隔离参数/渠道名隔离互斥锁与 IPC） | D07 | 预览版与现版 Tauri 互斥名冲突导致无法并行测试；崩溃后陈旧锁清理 |
| Tauri 内置 `tray` / `Window` / `async_runtime` | `src-tauri/src/main.rs` | 系统托盘、多窗口生命周期、托管 Tokio 运行时 | 分别由 D01 GPUI 窗口、D03 独立后台 Tokio 运行时、D07 托盘模块替代 | D01、D03、D07 | 隐藏窗口降频、主窗关闭最小化到托盘与退出清理协同 |

---

## 6. 持久化与系统状态盘点

| 持久化对象 | 现有路径 / 模块 | 存储内容与机制（未确认处标待查） | 复用与重写边界 | 后续任务 | 风险与待查项 |
| --- | --- | --- | --- | --- | --- |
| 任务与设置主数据库 | `crates/dl-persist` | 任务元数据、状态与用户设置（已知键 `clipboard_monitor`；底层引擎推测为 SQLite，具体文件名、目录、表结构、迁移版本及 WAL 模式**待查**） | **直接复用** `dl-persist`；D01/D03 增加隔离数据目录参数避免污染现版数据；D08 增加备份/恢复机制 | D01、D03、D06、D08 | 现版 Tauri 与 GPUI 预览版若共用同一数据库文件存在并发写锁或 schema 向前不兼容风险 |
| 断点与分片日志 | `crates/dl-journal`、`crates/dl-segment`、`crates/dl-io` | 分片下载状态、断点续传日志与临时文件（具体格式与存放路径**待查**） | **直接复用** | D03、D04、D05 | 异常退出/断电后的日志恢复完整性与孤立临时文件清理 |
| 前端本地偏好存储 | `ui/src/store.ts`、`ui/src/theme.ts`、`ui/src/i18n.ts` | 主题、语言、布局/筛选等是落盘到 `dl-persist` 还是 WebView `localStorage`（**待查**） | 若存在 `localStorage` 配置，D06 需提供一次性迁移读取或统一迁入 `dl-persist` | D01、D06 | 迁移后用户丢失主题/语言/列宽或快捷键偏好 |
| 运行日志目录 | `commands::open_logs_dir`、`tracing`（`src-tauri/src/main.rs`） | 应用诊断日志（落盘路径、轮转策略、级别配置与脱敏规则**待查**） | GPUI 侧初始化独立日志与隔离路径，D06 补齐敏感字段（Cookie/Token/代理密码/URL 凭据）脱敏 | D01、D06 | 敏感鉴权信息明文写入日志泄漏风险 |
| 任务导入导出文件 | `commands::export_tasks`、`commands::import_tasks` | 用户手动导出的任务备份（具体格式与字段版本**待查**） | 复用后端编解码逻辑，保证与现版双向兼容 | D04、D09 | 字段演进导致旧导出文件无法导入 |
| 外部工具缓存（yt-dlp / ffmpeg） | `src-tauri/src/ytdlp_update.rs`、`crates/dl-ytdlp` | 自动下载或用户指定的外部二进制及版本信息（存放路径与校验机制**待查**） | 复用下载与路径探测逻辑，确保隔离运行时不破坏现版二进制 | D05、D08 | 外部工具缺失提示、校验失败回退与权限（Unix `+x`） |
| 系统级注册状态 | `src-tauri/src/nm.rs`、`tauri_plugin_autostart` | 开机自启注册项、浏览器 Native Messaging 清单/注册表（具体 Host ID 与支持浏览器清单**待查**） | GPUI 侧必须区分**预览注册**与**正式注册**，卸载时完整清理 | D07、D08 | 预览测试误覆盖现版注册，导致用户现版扩展断连 |

---

## 7. 跨平台差异盘点（Windows / macOS / Linux）

### 7.1 Windows（高优先级，含上游并行修复同步要求）

- **已确认源码证据**：
  - `src-tauri/src/main.rs`：`#![cfg_attr(windows, windows_subsystem = "windows")]`，发布态 GUI 不弹出控制台窗口。
  - `src-tauri/src/main.rs`：存在 `#[cfg(windows)]` 平台专用代码块（具体实现内容**待查**，需核查是否涉及任务栏进度、窗口样式、托盘或 DPI）。
  - `src-tauri/src/commands.rs:727`：子进程启动显式设置 `.creation_flags(0x0800_0000)`（`CREATE_NO_WINDOW`），防止调用外部工具（如 yt-dlp/ffmpeg/系统工具，具体调用点**待查**）闪黑框。
  - `src-tauri/src/main.rs`：`dl_ipc::resolve_pipe_name(None)` 在 Windows 上对应命名管道（具体管道名格式与安全描述符**待查**）。
- **GPUI 迁移重点差异与风险**：
  - **渲染与图形设备（D01）**：DX11/DX12/Vulkan 后端在集成显卡、老旧驱动、远程桌面（RDP）或休眠唤醒时易发生设备丢失，必须实现友好的渲染设备异常提示与诊断日志。
  - **中文输入法与高 DPI（D01）**：验证微软拼音及主流第三方 IME 在 GPUI 输入框的组合态（preedit）、候选窗跟随与多显示器不同 DPI 缩放切换。
  - **子进程与后台无控制台（D05、D07）**：所有经由 `std::process::Command` / `tokio::process::Command` 拉起的子进程（`yt-dlp`、`ffmpeg`、探活、关机、文件定位等）必须统一封装并强制附带 `CREATE_NO_WINDOW`。
  - **文件锁与路径规则（D04、D05）**：Windows 文件占用锁会导致重命名、删除、覆盖失败；需处理非法文件名字符、保留设备名及长路径。
  - **桌面集成与分发（D07、D08）**：任务栏进度条（`ITaskbarList3`）、系统通知（Toast + AppUserModelID）、托盘图标与右键菜单、注册表开机自启、Native Messaging 注册表（`HKCU\Software\...`）、NSIS/MSI 安装包与升级替换占用文件处理。
  - **上游同步风险**：Windows 分支存在并行维护修复，每批开始前必须检查上游提交，避免回归已有 Windows 修复。

### 7.2 macOS

- **已确认源码证据**：
  - `src-tauri/src/main.rs`：开机自启动采用 `tauri_plugin_autostart::MacosLauncher::LaunchAgent`。
- **GPUI 迁移重点差异与风险**：
  - **渲染与窗口行为（D01、D07）**：Metal 渲染后端；关闭主窗通常隐藏而非退出进程，点击 Dock 图标恢复主窗；原生菜单栏与 `Cmd` 快捷键映射（D06）。
  - **IPC 与文件系统（D03、D05）**：`dl-ipc` 使用 Unix Domain Socket（具体路径**待查**）；Finder 定位文件与默认打开逻辑。
  - **权限与分发（D07、D08）**：系统通知需应用签名与授权；LaunchAgent plist 区分预览/正式标识；Native Messaging JSON 清单写入用户应用支持目录；`.app`/`.dmg` 签名与公证流程（具体现版 CI 配置**待查**）。

### 7.3 Linux

- **已确认源码证据**：给定摘录中未出现显式 `#[cfg(target_os = "linux")]` 代码（具体分支**待查**）。
- **GPUI 迁移重点差异与风险**：
  - **显示服务器双后端（D01、D07）**：Wayland 与 X11 行为差异显著——Wayland 下应用无法随意定位悬浮窗/置顶弹窗、非聚焦状态下读取剪贴板受限；中文 IME（fcitx5/ibus）与缩放（fractional scaling）需专项验证。
  - **渲染与桌面集成（D01、D07）**：Vulkan 驱动兼容性与异常提示；托盘依赖 StatusNotifierItem/AppIndicator（部分 GNOME 环境无原生托盘）；系统通知走 D-Bus；自启动走 `~/.config/autostart/*.desktop`；Native Messaging 清单按浏览器配置目录区分。
  - **打包与升级（D08）**：AppImage / `.deb` / `.rpm` 打包形态与自升级覆盖策略（现版支持格式**待查**）。

---

## 8. 复用与重写总览（按后续任务 D01–D09 路由）

| 后续任务 | 涉及现有路径 | 复用部分 | 重写 / 新增部分 | 核心风险 |
| --- | --- | --- | --- | --- |
| **D01** | `crates/dl-*`（保持默认构建不变）；参考 `ui/src/theme.ts`、`ErrorBoundary.tsx` | 保持原 Tauri 工作区默认构建不变 | 独立 GPUI Kit 工程与锁依赖；窗口、字体与中文 IME、主题、缩放、退出、日志、渲染设备异常提示、隔离运行参数、固定种子演示数据 | 依赖版本冲突影响原构建；Windows IME 与渲染异常兜底 |
| **D02** | 参考 `ui/src/components/TaskRow.tsx`、`TransferPanel.tsx`、`store.ts`、`format.ts`、`eta.ts` | 无直接代码复用（纯 UI 重写） | 虚拟任务列表、总速、筛选搜索、排序、选中锚点、批量工具栏、固定行高切换、差量刷新、高频进度合并、终态不丢、隐藏窗降频、可重放事件序列与性能计数 | 虚拟列表滚动抖动、选中锚点与批量操作边界、终态被合帧吞掉 |
| **D03** | `crates/dl-engine`、`dl-persist`、`dl-model`、`dl-error`、`dl-io`、`dl-segment`、`dl-net`、`dl-throttle`、`dl-journal`、`dl-filename`、`dl-testserver`；`src-tauri/src/commands.rs`、`schedule.rs` | 直接复用全部核心 `dl-*` crate 与测试服务器 | 抽取无 Tauri 依赖的应用服务 crate；后台 Tokio 运行时、快照+增量订阅、断线重同步、去重、有界队列、错误反馈、取消与退出清理、隔离本地 HTTP 集成验证 | 从 `src-tauri` 抽离业务时破坏现版 Tauri 行为；退出清理挂死 |
| **D04** | `src-tauri/src/commands.rs`；参考 `ui/src/components/AddDialog.tsx`、`urlDetect.ts`、`fileTypes.ts` | 复用添加/暂停/恢复/取消/重试/队列/限速/导入导出应用服务 | 快速粘贴、批量添加、剪贴板建议与草稿、新建与高级设置、重名与目录、文件类型、队列优先级与拖排、删除确认、导入导出对话框 | 虚拟列表拖拽排序与筛选态冲突；重名策略与批量错误部分失败反馈 |
| **D05** | `crates/dl-ytdlp`、`dl-server`；`src-tauri/src/browser_download.rs`、`progress.rs`、`completed.rs`、`commands.rs`；参考 `DetailDrawer.tsx`、`SniffPanel.tsx`、`BrowserDownloadDialog.tsx`、`download-progress.tsx`、`download-complete.tsx` | 复用探测、媒体/站点解析、镜像、嗅探、校验、待确认队列核心逻辑 | 任务详情与分段进度、右键菜单、文件定位/打开、修改链接、校验 UI、失败恢复、HLS/DASH/yt-dlp/ffmpeg 流程、独立进度窗与浏览器下载确认流程 | 媒体探测与校验阻塞 UI 线程；Windows 子进程黑框；外部工具缺失处理 |
| **D06** | `crates/dl-remote`、`dl-net`、`dl-persist`；`src-tauri/src/commands.rs`；参考 `SettingsDialog.tsx`、`NetworkPanel.tsx`、`NetDiagPage.tsx`、`i18n.ts`、`serviceIcons.ts` | 复用设置读写、`dl-remote`、代理与网络诊断/测速核心 | 设置迁移、快捷键、中英文、主题、代理与站点规则、诊断与测速 UI、日志脱敏、远程控制开关 | 外部检测误自动触发违反约束；`localStorage` 迁移遗漏；敏感信息进日志 |
| **D07** | `crates/dl-ipc`、`dl-cli`、`dl-server`；`src-tauri/src/main.rs`、`nm.rs`、`power.rs`；参考 `ExtensionDialog.tsx` | 复用 `dl-ipc`、`dl-cli`、`nm.rs` 核心注册逻辑、`power.rs` 核心逻辑 | 托盘与隐藏、单实例、开机自启、系统通知、任务栏进度、剪贴板监听、NM 与桥接、完成后操作、Windows 无控制台、预览与正式注册隔离 | 与 Tauri 现版并存冲突（管道/端口/单实例/自启/NM）；Wayland 限制 |
| **D08** | `src-tauri/src/app_update.rs`、`commands.rs`；参考 `ui/src/updater.ts` | 复用数据库核心与现有图标/许可证资源 | 三平台 CI 与安装包、图标与许可证集成、升级清单与签名校验（测试密钥+隔离渠道）、数据库备份恢复、卸载清理与旧版兼容 | 签名与升级替换失败导致不可恢复；升级前后数据库 schema 不可回退 |
| **D09** | 全部迁移产物与现版 Tauri | — | 候选版本、功能与行为差异清单、迁移说明、回退工具、发布检查表（未授权不推送、不发版） | 切换决策前双端行为漂移导致回退成本升高 |

---

## 9. 待查项集中清单（进入 D01–D08 前须逐项核实）

1. **`src-tauri/src/main.rs` 未展开片段**：开头两处 `tauri::async_runtime::spawn` 的实际逻辑、`#[cfg(windows)]` 块具体实现、托盘右键菜单项清单、`download-dismiss` 的触发条件与 `tauri.conf.json` 多窗口属性配置。
2. **完整事件与载荷协议**：`engine-event`、`clipboard-url`、`browser-sniff-event`、`downloads-submitted`、`app-update-progress`、`net-speed-progress` 的具体数据结构，以及 `ytdlp_update.rs` / `app_update.rs` 是否存在未在摘录中出现的额外事件。
3. **命令语义细节**：`commands::search_content` 的具体功能边界（本地搜索还是外部搜索）；`commands::download_options` 依赖的所有设置项与代理/站点规则装配方式；`tasks_updated_since` 的增量游标类型。
4. **持久化 Schema 与前端存储**：`dl-persist` 数据库引擎、文件路径、表结构、迁移版本；`dl-journal` 续传日志格式；`ui/src/*` 是否依赖 `localStorage` 保存主题/语言/布局/快捷偏好。
5. **外部检测与自动更新时机**：`ytdlp_update::spawn` 与 `check_app_update` 当前是否在应用启动时自动发起外网请求，以便在 D06/D08 严格落实“外部检测须手动触发”与隔离渠道策略。
6. **IPC、扩展桥接与 Native Messaging**：`dl-ipc` 三平台端点命名规则、`dl-cli` 是否兼任 NM Host、`dl-server` 监听端口与鉴权方式、`nm.rs` 支持的浏览器注册路径。
7. **现有构建、测试与打包配置**：工作区根 `Cargo.toml`、`src-tauri/Cargo.toml`、CI 流水线、安装包格式及并行维护分支中的最新 Windows 修复提交。

---

## 10. 批交付交接信息（D00）

- **变更文件**：仅产出 `docs/gpui/inventory.md`（无任何源码、配置或依赖变更）。
- **构建及运行命令**：不适用（D00 仅文档盘点，未触碰代码，原工作区构建与运行方式保持不变）。
- **必要测试**：人工核对盘点覆盖度（`generate_handler!` 全部 63 项命令完整名称 100% 列出且无重复遗漏；10 项已确认事件、8 项 Tauri 插件、16 个 workspace crate、10 个 `src-tauri/src` 模块与 33 个 `ui/src` 文件路径均已纳入映射）。
- **环境依赖**：无新增环境依赖。
- **已知限制**：本次盘点严格依据已提供的源码摘录与路径清单，未读取未提供的文件全文，相关内部实现与配置细节均已显式标注“待查”，须在对应前置批次（D01–D08）开工前补充核查。
- **回退方式**：直接删除 `docs/gpui/inventory.md` 即可完整回退。
- **交接声明**：本文档仅用于 D00 开发自测与任务交接，**不构成验收签署**。
