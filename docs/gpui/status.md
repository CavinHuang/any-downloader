# GPUI 迁移记录

基线 3cb69fa。所有阶段以 README 中的门槛为准。

|批次|开发|代码验收|UI 验收|
|---|---|---|---|
|D00|[清单](inventory.md) 134d6c6|C00 清单覆盖通过|不适用，只有清单|
|D01|Windows 候选已构建|编译与启动通过|U01 初检通过，跨 DPI、输入法待测|
|D02|虚拟列表、筛选、隐藏窗口降频与 60 s 长跑已交付|C02 隔离同口径 Tauri vs GPUI 对比完成（10k 内存 -85.5%、滚动 CPU -88.9%）；GPUI 60 s × 3 轮 p95=18.45 ms、零终态丢失|U02 滚动和搜索初检通过；860×540 左侧栏完整可见已复核|
|D03|Windows 独立预览接入 dl-engine|本地 HTTP 闭环通过，积压与异常退出待补测|U03 七张截图初检通过|
|D04–05|全功能接入已交付（高级操作/嗅探/HLS/确认流）|C04–05 本地集成 28 项通过，异常强杀与媒体合并全集待补测|U04–05 静态复核无硬性阻断，动态/IME/多 DPI 待补|
|D06–07|设置持久化/诊断/扩展 HTTP 桥接与桌面集成已交付|本地协议/隔离/注册表未污染已核，跨平台与无闪窗待补|U06 静态复核无硬性阻断，U07 托盘与重连待实测|
|D08–09|Windows 预览候选 `v0.9.0-preview.1` 已交付（全部 5 项延期项已纳入：电源动作与 30 秒倒计时、独立完成浮窗、GPUI 拖拽队列排序、全文正文搜索、独立网速测试窗口；并接入 Windows CI NSIS 自动打包）|C08–09 全仓本地回归与三平台 CI 通过（`GPUI Preview CI #53061157086`，Windows/macOS/Ubuntu 各 `60/60`、`clippy -D warnings` 零警告、Windows CI 产出 NSIS `*-setup.exe`；工作区 201 / 扩展 transport / 前端 11）；正式签名待配置|U08–09 独立复核 **7/7 通过**（0 阻断，全套 **30** 张截图归档）；多 DPI/真实 IME 候选窗/macOS/Linux 实机交互待测|

## C00 · Codex 独立复核

基线 3cb69fa，交付 134d6c6，仅新增文档。Antigravity 非交互命令授权不可用，开发方根据提供的源码摘录生成文档并返回修订行。Codex 从 src-tauri/src/main.rs 的 generate_handler!、plugin 和 src-tauri/src 下 emit 提取名称，逐项比对 63 个命令、10 个事件和 8 个插件，缺项为零。10 个事件名在 ui/src 均可找到。对照 commands.rs、App.tsx、TaskRow.tsx、DetailDrawer.tsx 与 i18n.ts 复核了删除语义、入队和优先级调用位置，三项已由开发方修订。git diff --check 通过。

本结论只覆盖迁移目录完整性与上述抽查，不代表所有实现细节或运行行为已经验证。清单中的待查项须在所属批次核实。尚无新客户端、性能基线或 UI 结果。下一步为 C02 旧版基线和 D01 隔离原型。

## 2026-12-31 · 新分支与首轮验收

feature/gpui-0.9 从 origin/main 3d9f88b（v0.8.3）建立，只移植三份规划及盘点提交。历史清单基于 3cb69fa，本分支保留正式版 React 界面，未合入旧分支界面试验。v0.8.3 已调整 Windows 扩展优先使用 HTTP 桥、禁用原生消息回退，并跳过 yt-dlp 版本探测。D07 以实际新基线为准。

- D01 数据分支 gpui/d01-data 与窗口分支 gpui/d01-shell 分离，首轮候选 3eab79e。仅内存模拟，禁止当作正式下载器使用。UI 复核在独立目录进行。
- Windows x64 本地验收使用 Rust 1.100.1，1.99.1 无法编译 gpui-macros。进入 native-ui 执行 cargo +1.100.1 fmt --check、cargo +1.100.1 clippy --locked --all-targets -- -D warnings、cargo +1.100.1 test --locked 和 cargo +1.100.1 build --release --locked。6 项测试通过。旧版 cargo test --workspace --locked 通过 201 项，前端 store 11 项，扩展通信回归通过。
- 首轮候选 SHA256 为 B7F03C0F548CA062C47F1AD282719779AECC9D8C3E6BCB9A1AC43A542B9600DF。以 --count 10000 --active 32 分别加和不加 --dark 启动，自动化确认窗口创建、正常退出。Antigravity 独立静态检查确认中文正常，退回深色标题栏、留白、对比度问题。此时固定六行，尚未做虚拟滚动。
- [旧前端参考采样](web-baseline.jsonl) 使用 v0.8.3 生产前端、无头 Edge、1280×820、模拟事件、预热 2 秒、采样 60 秒。每 100 ms 向每个活动任务发送一次进度；7 组各 3 轮。ms 依次为 requestAnimationFrame 回调间隔 p50、p95、p99。各组 p95 在 16.7–16.8 ms。测量期间有并行编译。未包含桌面进程、真实 IPC、物理呈现时间、输入延迟和资源消耗，不能用作 GPUI 优势证明。正式对比需在 D02 后另做。

## 2026-12-31 · Windows 复检 26d7ad4

Antigravity 两条开发线并行交付，Codex 复审后集成。Windows 标题栏主题和文字对比度修订 136b458，虚拟列表 f642fcf，滚动条、搜索定位及百分比对齐 26d7ad4。固定种子、总数和活动数可通过 --seed 42 --count 10000 --active 32 指定。

- 复跑原生 fmt、Clippy、6 项测试及 release build 通过。SHA256 为 329BBCDA1E2D72FE9EB92ED9D4D582609C58A5325FDDAD837FB392C080972B34。
- Windows 125% 缩放，1400×960 及 1080×720，浅色及深色窗口正常退出，系统标题栏 DWM 标志分别为 0、1。测试进程向本次预览窗口发送滚轮、点击和字符消息。独立 Antigravity 会话检查 5 张截图，确认列表移动、滚动后输入 00001 唯一匹配且可见，中文、基础列对齐与主题无阻断性问题。证据保存在本地 .smoke/native-26d7ad4 下。
- 后续 UI 项包括筛选一键清空、进度列间距、减少标题重复、品牌图标、滚动条可发现性。滚动中视口边缘可见部分行。未覆盖真实输入法、多显示器或所有 DPI。
- D02 仍需选择与批量操作、排序、行密度、进度事件回放、隐藏降频和桌面端性能测量。未接入下载引擎，不能作为正式替换包。

## 2026-12-31 · GPUI 全页面交互预览

代码 cb5aa24。Windows x64 可执行文件 SHA256 为 80BA658A9765075C814B47E89CFDB718AEF5B16B8FD686EDEE919E85A2A2FC2F。构建和操作方法见 [预览说明](../../native-ui/README.md)。

按界面优先的要求提前实现后续阶段的页面。五个 Antigravity 开发会话独立交付 shell、list、flows、tools、network。Codex 执行集成、代码验收及针对预览窗口的消息回放。独立 Antigravity 会话仅对隔离截图做视觉复核。

- 交付下载列表、新建、确认、详情、进度、完成、资源嗅探、网络诊断、设置、浏览器扩展十个页面。任务状态、速度、服务请求和代理均为演示。D03–D09 真实集成与发布门槛仍有效。
- Rust 1.100.1 格式、严格 Clippy、9 项测试及锁定依赖的 release 构建通过。Windows 125% 缩放，1350×900 和 1080×720。回放万条任务、选择与暂停、搜索、示例链接、确认、完成、明暗主题、侧栏、工具页滚动、五个设置页签和模拟扩展握手。没有更改正式版数据。
- 27 张截图位于本地 .smoke/full-ui。首轮发现小窗口导航截断，后续发现扩展提示导致按钮移位，均已修复。末轮主要 25 张与上一版逐文件哈希一致，另外两张验证握手后关键按钮可见及诊断仍为未启动。扩展页初始视口仅露出安装步骤卡片顶部，已回放滚动确认可达，滚动提示仍可改进。
- 后续还需验证快捷键和中文输入法、跨屏和多平台、实时事件与性能，补足系统主题、持久化、右键、拖排、真实文件和服务操作。预览包不进入更新渠道。

## 2026-12-31 · GPUI 真实下载预览

按用户要求提前在独立预览分支接入引擎，原有 D02 性能决策和正式版切换门槛保留。Antigravity 分会话实现后台服务、窗口状态、列表、创建与任务操作。Codex 集成并独立执行代码审查、测试和 Windows 窗口回放。正式版代码与任务库保持隔离。

- 默认开启真实下载。独立 Tokio 运行时、实例锁、SQLite、启动恢复、队列调度、128 条命令缓冲、按 ID 合并进度、事件滞后后重取快照、100 ms 界面轮询、退出协作暂停。演示参数见 [使用说明](../../native-ui/README.md)。
- Rust 1.100.1 格式、严格 Clippy、锁定依赖的 release 构建通过。预览端 12 项测试通过，覆盖本地 Range 中断、重启恢复、文件一致性、实例互斥、取消及 404 后重试。dl-engine 回归 116 项通过，1 项忽略。
- Windows x64 125% 缩放，1350×900。候选程序 SHA256 为 8733CE56729F110DD9F9D3E3F7C13209F9F3AD9BD6F6A4B300B86523B90B16C1。在隔离目录通过窗口添加本地 HTTP 任务，传输中关窗后 SQLite 为 paused，断点 2506752 字节。重启手动恢复，终态 done，16 MiB 成品逐字节一致。数据库 downloaded_bytes 是节流检查点，完成显示结合终态和总大小。另行回放暂停、恢复和取消确认，验证 canceled 落库。
- 独立 Antigravity 会话静态复核新建、确认、进度、列表、重启、完成及详情七张截图，未见阻塞问题。截图和候选包保存在本地 .smoke/Anything-GPUI-engine-*.zip。未发布。
- 仍需覆盖大规模事件积压、强杀恢复、重名冲突、媒体流程与跨平台。设置页代理、限速、并发及网络诊断等尚未接入。

## 2026-12-31 · GPUI 全功能接入（设置/诊断/嗅探/扩展桥接/高级操作/桌面集成）

在 `feature/gpui-0.9` 上集成全部 7 个新增模块（`live.rs`、`bridge.rs`、`capture.rs`、`desktop.rs`、`net.rs`、`ops.rs`、`prefs.rs`），并同步完成浏览器扩展弹窗配对令牌界面（`extension/popup.html`、`extension/popup.js`）。集成期间修正了若干审核问题：`MainView::removed` 的选中集合清理字段、`bridge.rs` / `capture.rs` 空目录回退至隔离预览目录 `service::downloads()`、`net.rs` 退出时自动取消测速任务、`prefs.rs` 的 `preserve_mtime` 默认值对齐引擎（`true`）以及检查更新走 `engine.effective_proxy()`、`flows.rs` 真实模式分片数文案对齐配置。

- **候选可执行文件**：`E:\cargo-target\release\anything-native-preview.exe`，SHA256 为 `B051A1A14F6E3ADEA6F4F31D43F1F35AE53E2B24F17A0241392ED3A0E774F73C`。打包文件为本地 `.smoke/Anything-GPUI-full-windows-x64.zip` 与 `.smoke/Anything-GPUI-full-screenshots.zip`。
- **自动化验证**：
  - `native-ui`：`cargo +1.100.1 fmt --check`、`rustfmt +1.100.1 --edition 2024 --check src/shell.rs`、`cargo +1.100.1 clippy --release --locked --all-targets -- -D warnings` 全部通过（零警告）。
  - `native-ui` 测试：`cargo +1.100.1 test --release --locked` **28 passed, 0 failed**，覆盖单元脱敏/校验测试以及 4 组端到端集成测试（设置持久化与引擎生效、重命名/换链/优先级/SHA-256/安全移除保留成品及队列重排、本地网页嗅探与合成 MPEG-TS 分片 HLS 下载合并、HTTP 桥接 Origin 403 / Token 401 / 危险字段拒绝 / 人工确认与目录隔离）。
  - 既有工作区回归：`cargo test --workspace --locked` **201 passed, 0 failed, 3 ignored**。
  - 扩展与前端测试：`node scripts/test_extension_transport.cjs` 通过；`node scripts/test_extension_ui.cjs`（使用 Volta `@playwright/test`，新增配对令牌保存/清除及 `#btn-bridge-token-clear` Shift+Tab 焦点环断言）通过；`ui` 目录 `npm run test:store` **11 passed, 0 failed**。
- **Windows 隔离冒烟实测**：`125%` DPI，浅色 `1332×853` 客户区（1350×900 外框）与深色 `1062×673` 客户区（1080×720 外框），使用独立 `ANYTHING_GPUI_ROOT=.smoke/d04-root` 和本地 HTTP 服务。完成 `demo.bin` 下载并逐字节核对一致，验证详情页高级操作面板、本地 `page.html` 嗅探发现 4 条资源、网络诊断初始未自动请求、设置 5 页签、扩展桥接按需启停及脱敏令牌（`9d0d8812…8f38`）。两次运行退出码均为 `0`，启动日志无 panic，注册表 `HKCU\...\Run\AnythingGPUIpreview` 无残留。
- **独立 UI 审查**：只读子会话在未读取源码的情况下审查全部 13 张 `.smoke/d04/*.png` 截图。结论：**无硬性阻断问题**，中文显示正常、扩展令牌已脱敏、网络诊断无虚假数据、深色小窗口控件完整可达；记录 2 项静态观测提示（详情页因脚本下滚 16 格截图使顶边滚入标题栏、窄窗输入框显示长路径无省略号）及若干轻微打磨建议（品牌名统一、侧栏分组标题提亮、优先级/限速预设选中态、代理禁用态、禁用/空态文案等），留待后续体验打磨批次处理。
- **尚未完成**：正式版仍保留 `v0.8.3`；安装包/自动更新、跨平台实机验证、与 `v0.8.3` 的原生性能对比基准（C02）、以及 U01–U07 动态/IME/多 DPI/托盘/扩展重连验收仍待执行。

## 2026-12-31 · UI 打磨、原生选择器、导入导出/迁库、隐藏降频、压测与 C02 原生基准

- **新增能力**：
  - `native-ui/src/migrate.rs`：实现不含敏感头的 JSON 任务导出/导入（默认暂停态、路径与协议校验）及 v0.8.x SQLite 只读拷贝校验、备份迁移与回退函数。
  - `native-ui/src/desktop.rs`：补齐 Windows 原生 `rfd` 目录/可执行文件/JSON 选择器（接入新建页、设置页常规/媒体/高级）与隐藏/最小化窗口检测；`shell.rs` 启用后台降频（隐藏时轮询降为 1 Hz、托盘保持 5 Hz）。
  - `native-ui/src/service.rs` 与 `ops.rs`：新增 `Record::priority` 并在详情页高亮当前优先级；同步完成 U04–U06 复核提出的打磨项（侧栏分组标题提亮、`外观主题`/`0 B/s`/`排序：默认`/`布局：舒适`/`Anything Downloader`、`不限` 预设高亮、代理提示文案、空嗅探列表隐藏 `清空嗅探`、嗅探类型与来源全中文化、桌面集成开关文案统一为 `已开启`/`未开启`）。
  - `main.rs` 与 `shell.rs`：新增可选 `--bench-secs` / `--bench-out` 基准回放模式。
- **候选可执行文件**：`E:\cargo-target\release\anything-native-preview.exe`，最终 SHA256 为 `883763DEEB20292ED0E2D9E68A434FD10FA4A0C0C8EB5D731124EC522C8826D4`。C02 性能基准采样于 `capture.rs` `source_label` 15 行本地化微调前的版本（SHA256 `3435EB699E64CDA1C5C04E1160B995867B7C12B77A9B4FFF69F66E5B058F12F0`，详见 [性能基准报告](perf-benchmark.md) 与 [原始数据](gpui-perf.jsonl)）。
- **自动化验证**：
  - `native-ui`：`cargo +1.100.1 fmt --check`、`rustfmt +1.100.1 --edition 2024 --check src/shell.rs`、`cargo +1.100.1 clippy --release --locked --all-targets -- -D warnings` 全部通过（零警告）。
  - `native-ui` 测试：`cargo +1.100.1 test --release --locked` **33 passed, 0 failed**（新增 `name_collision_rename_and_skip_policies`、`crash_recovery_from_stale_downloading_row`、`event_backlog_and_rapid_progress_preserves_terminal_state`、`export_import_json_and_v08_db_migration_with_rollback` 及 `migrate` 校验单测）。
  - 既有工作区回归：`cargo test --workspace --locked` **201 passed, 0 failed, 3 ignored**；`node scripts/test_extension_transport.cjs`、`node scripts/test_extension_ui.cjs` 及 `ui` `npm run test:store`（11/11）全部通过。
- **C02 性能摘要（Windows 11 / Ryzen 5 7600X / 31.2 GB / 125% DPI）**：
  - 10,000 任务 + 32 活动 60 Hz 连续滚动回放（3 轮中位数）：首帧 **354.95 ms**，帧间隔 **p50 16.70 / p95 18.49 / p99 19.31 ms**，工作集 **84.47 MB**（峰值 88.93 MB），终态丢失 **0**。
  - 真实 SQLite 10,000 条冷启动：首窗 **392.98 ms**，前台 WS **98.23 MB** / Private **105.84 MB**；最小化静置 10 s 私有内存增量 **0.00 MB**，单核 CPU **0.62%**。
  - 未启动旧版 Tauri `dl-app.exe` 进行同口径对比（因其启动会无条件执行 `nm::ensure_registered()` 改动 HKCU 注册表）。
- **独立 UI 复核**：重抓全部 13 张 `.smoke/d04/*.png` 后由独立只读子会话复审；首轮检出 `11-extension-started.png` 因说明行缩短导致脚本未点中 `启动桥接` 以及 `03-sniff-live.png` “来源”未中文化，已修复并重抓重审，最终结论 **通过**（令牌脱敏 `21b9b535…8880`、空嗅探列表隐藏 `清空嗅探`、嗅探类型与来源全中文化均已核实；残留轻微标点/禁用态建议记录待后续处理）。
- **打包**：本地 `.smoke/Anything-GPUI-full-windows-x64.zip` 与 `.smoke/Anything-GPUI-full-screenshots.zip` 已按本轮构建更新。
- **尚未完成**：安装包/签名/自动更新（D08–D09）、macOS/Linux 实机验证、同口径 Tauri 桌面端性能对比及 60 s 长跑/ETW 测量、U01–U07 动态/IME/多 DPI/托盘/扩展重连验收。

## 2026-12-31 · D08–D09 Windows 发布候选收尾（`v0.9.0-preview.1`）

在 `feature/gpui-0.9` 上完成 Windows 预览候选收尾交付，正式版 `v0.8.3` 与 `main` 保持不变，未推送或发布。

- **新增与变更**：
  - Windows 资源与版本：`native-ui/Cargo.toml` 升至 `0.9.0-preview.1`，新增 `native-ui/app.rc` 与 `native-ui/build.rs` 嵌入官方图标 `../src-tauri/icons/icon.ico` 及 `VS_VERSION_INFO`（`ProductName = Anything Downloader (GPUI Preview)`，`FileDescription = Anything Downloader Native Preview`，`FileVersion = 0.9.0-preview.1`）。
  - 更新校验层：`native-ui/src/updater.rs` 嵌入 `src-tauri/tauri.conf.json` 公钥，实现清单解析、GitHub Release 下载 URL 白名单、`minisign-verify` 验签及 `version:` 可信注释绑定、暂存目录失败清理，以及按代理执行的只读手动检查（`prefs.rs` 复用该实现）。
  - CLI 维护与 UI 收尾：`native-ui/src/main.rs` 新增 `--version`、`--migrate-from <SOURCE_DB>`、`--rollback-from <BACKUP_DB>`（与数据目录 `.lock` 独占锁互斥，占用时返回退出码 `2`）；`flows.rs` 增加 `page_frame` 底部 `.pb_6()` 留白；`prefs.rs` 为非自定义代理态输入框增加置灰（`opacity(0.65)`）与说明文案，并高亮当前画质预设（默认 `最佳`）。
  - 隔离 CI、打包脚本与对账文档：新增 `.github/workflows/gpui-ci.yml`（三平台独立工作流，仅在 `workflow_dispatch` / 相关路径 PR / `feature/gpui-*` 触发）、`scripts/package-gpui.ps1` 与 [发布候选检查表](release-checklist.md)（完整对账 63 项命令、10 项事件、8 项插件与迁移回退手册）。
- **构建产物与校验和**：
  - 可执行文件：`E:\cargo-target\release\anything-native-preview.exe`（`40,409,600` bytes），SHA256 `1DF61D3A08CB666258E81E6094FA64D79A8F68E8B63A692A7838532398558C69`。
  - 便携打包（`.smoke/dist/`，经 `pwsh -File scripts/package-gpui.ps1 -SkipBuild` 生成，含更新后的 `native-ui/README.md`）：
    - `Anything-GPUI-v0.9.0-preview.1-windows-x64.zip`（`14,941,769` bytes），SHA256 `775416F521C0845BB0E836EABD47D109D496BC6921F2668DA091CACCF2557C0B`。
    - `anything-downloader-extension.zip`（`178,391` bytes），SHA256 `297B686FE0F1F6B10A77AF6FD983BE1CF5E207812D0F75587EEEBB45983D4801`。
    - 同步生成 `SHA256SUMS.txt` 与 `gpui-preview-manifest.json`（`channel: "gpui-preview"`，`requires_minisign_before_release: true`）。
  - 本地复核包：`.smoke/Anything-GPUI-full-windows-x64.zip`（`14,764,813` bytes，SHA256 `B8CECD241914FCBC46AABCDCA32A58A5F8EA058A0A46B10B7921FE4180CC8CE7`）与 `.smoke/Anything-GPUI-full-screenshots.zip`（15 张 PNG，`976,447` bytes，SHA256 `A695F054879DCB3528BB13B14083F71450B663F4B5665A966C9D1FB41C59F5F5`）。
- **自动化验证与 CLI 实测**：
  - `native-ui`：`cargo +1.100.1 fmt --check`、`rustfmt +1.100.1 --edition 2024 --check src/shell.rs`、`cargo +1.100.1 clippy --release --locked --all-targets -- -D warnings` 全部通过（零警告）；`cargo +1.100.1 test --release --locked` **37 passed, 0 failed**（含新增 `updater` 验签/URL 校验单测及 `updater_staging_download_verifies_and_cleans_up_on_corruption` 集成测试）。
  - 既有回归：`cargo test --workspace --locked` **201 passed, 0 failed, 3 ignored**；`node scripts/test_extension_transport.cjs`、`node scripts/test_extension_ui.cjs`（Volta `@playwright/test`）与 `ui` `npm run test:store`（**11 passed, 0 failed**）全部通过。
  - CLI 维护参数实测：`--version` 输出 `anything-native-preview 0.9.0-preview.1`（rc=0）；`--migrate-from` 成功迁移测试库并输出备份路径（rc=0，源库未改动）；`--rollback-from` 回退校验通过（rc=0）；实例运行占用期间执行 `--migrate-from` 返回退出码 `2`。
- **动态 QA 与独立 UI 复核**：
  - Windows 11（125% DPI）动态 QA（`.smoke/d04/qa_dynamic.py`）：覆盖 `U01`（`860×540`、`1080×720`、`1440×900` 深浅主题正常启退）、`U02+U03`（万条滚动、`Ctrl+K` 搜索 `00001`、`Ctrl+N` 新建、`Esc`）、`U06`（并发 `+` → `保存并应用` 落库 `2` 并重载一致）、`U07`（双实例启动提示与 `.lock` 互斥、`PRAGMA integrity_check == ok`、无 `AnythingGPUIpreview` 注册表残留）。同时重跑 `.smoke/d04/capture.py` 刷新 `01`–`13` 截图，`demo.bin` 逐字节校验一致，日志无报错。
  - 独立只读 UI 复核（未读取源码）审阅 `06`–`09`、`14-min-860x540.png`、`15-second-instance.png`，结论：**存在轻微建议项（无硬性阻断）**。`07`/`09` 通过；`06` 代理非自定义置灰清晰（建议可加极浅灰底）；`15` 重复实例提示明确（建议圆点改琥珀色）；`08-settings-advanced.png` 按钮文字完整但卡片底边/圆角仍贴近状态栏顶线且无滚动条提示；`14-min-860x540.png`（演示 20 条）右侧列表清晰，左侧栏在 `外观主题` 上方仅露出至 `资源嗅探`，`网络诊断`/`下载设置`/`浏览器扩展` 需滚动访问且缺少可见滚动条指示。
- **注记与仍待满足的正式切换门槛**：
  - 既有 [性能基准报告](perf-benchmark.md) 采样于 `source_label` 及 D08 资源/更新模块合入前的构建（SHA256 `3435EB699E64CDA1C5C04E1160B995867B7C12B77A9B4FFF69F66E5B058F12F0`），未启动 `dl-app.exe`（规避 `nm::ensure_registered()` 改动 HKCU 注册表）。
  - 正式切换仍受 [发布候选检查表](release-checklist.md#5-正式切换前仍须满足的门槛阻塞项诚实清单) 约束：macOS/Linux 原生实机验证、100%/150%/200% DPI 与微软拼音 IME 动态验收、隔离版 Tauri 60 s 与 ETW 性能对比、正式安装包/代码签名/生产 minisign 私钥发布链路及延期项产品决策。

## 2026-12-31 · 4 项轻微 UI 细节修复与隔离版 Tauri vs GPUI C02 同口径对比

在 `feature/gpui-0.9` 上完成末轮 UI 细节打磨，并为 `src-tauri` 补齐零污染隔离启动开关（`ANYTHING_DL_ISOLATED=1`），首次完成真实 SQLite 整棵进程树 **Tauri `dl-app.exe` vs GPUI `anything-native-preview.exe`** 同口径对比及 GPUI **60 s × 3 轮** 帧率长跑。未推送，未改动 `main` / 正式版 `v0.8.3`。

- **4 项轻微 UI 修复**：
  - `native-ui/src/prefs.rs`：代理非自定义态改用真正 `.disabled(true)` 并叠加浅灰/深灰底板（浅色 `0xeef2f7` / 深色 `0x1e2636`）提升禁用态辨识度；设置“高级”页合并冲突策略与文件属性为单行，消除底边贴近状态栏问题。
  - `native-ui/src/shell.rs`：新增 `tight` 档位（视口高 `< 470 px`）并在 `< 370 px` 显示滚动提示条 `↕ 滚动查看更多导航`，使 `860×540` 125% DPI 下左侧栏全部 7 个筛选与 4 个工具项完整可见；新增 `is_warning_notice()`，将重复实例/错误/拒绝等提示圆点改为琥珀色 `#f59e0b`。
  - `native-ui/src/engine_tests.rs`：新增 `warning_notice_classification_matches_errors_and_instance_lock` 单测。
- **Tauri 隔离开关**：`src-tauri/src/main.rs` 新增可选 `ANYTHING_DL_ISOLATED=1`（默认关闭，行为零变化）：跳过 `nm::ensure_registered()` 与 `single_instance` 插件，将全部窗口 WebView2 `data_directory` 重定向至 `<ANYTHING_DL_DATA_DIR>\webview2`，并在主窗 `CloseRequested` 时释放防休眠、请求暂停后调用 `app.exit(0)`。
- **验证与构建产物**：
  - `native-ui`：`cargo +1.100.1 fmt --check`、`rustfmt +1.100.1 --edition 2024 --check src/shell.rs`、`clippy --release --locked --all-targets -- -D warnings` 全部零警告通过；测试 **38 passed, 0 failed**。
  - 工作区：`cargo fmt --all -- --check`、`clippy --workspace --locked --all-targets -- -D warnings` 全部零警告通过；测试 **201 passed, 0 failed, 3 ignored**；`dl-app.exe` Release 构建成功（`30,913,024` bytes，SHA256 `3C2BBF4047A9C9EA464C254B26C3C5D715202DCA1136461C8BBC69897B219C64`）。
  - 独立只读 UI 复核（未读取源码）审阅 `06`、`08`、`12`、`14`、`15`：**4 项修复目标全部通过**（`06`/`08`/`14`/`15` 均为 `通过`）；`12-dark-settings.png` 布局完整无影响，额外记录一条深色模式页头副标题对比度偏低的轻微建议及长路径输入框贴边观测。
- **C02 同口径对比与 60 s 长跑（完整报告见 [perf-benchmark.md](perf-benchmark.md)）**：
  - 10,000 条真实 SQLite（3 轮中位，125% DPI，`1080×720`）：GPUI **1** 进程 vs Tauri **10** 进程（含 9 个 `msedgewebview2.exe`）；前台工作集 **96.57 MB** vs **666.72 MB（-85.5%）**；私有提交 **107.82 MB** vs **383.50 MB（-71.9%）**；20 Hz 持续滚动峰值工作集 **98.57 MB** vs **735.36 MB（-86.6%）**；滚动期单核 CPU **4.21%** vs **37.84%（-88.9%）**；最小化静置单核 CPU **1.44%**（60 s 轮 `1.20%`）vs **3.71%**（60 s 轮 `3.87%`）。
  - GPUI `10,000 / 32` **60 s × 3 轮**（中位）：首帧 **354.36 ms**，帧间隔 **p50 16.65 / p95 18.45 / p99 19.22 ms**，工作集 **83.75 MB**（峰值 `88.31 MB`），期间私有内存变化 **-1.74 MB**，终态丢失 **0**。
  - 全程核验 `HKCU\...\NativeMessagingHosts\anything_dl`（Chrome/Edge）、`HKCU\...\Run\AnythingGPUIpreview`（不存在）及 `%LOCALAPPDATA%\com.anythingdownloader.app\EBWebView`（341 文件 / `81,444,919` 字节）**零变动**，退出后无残留进程且 SQLite `PRAGMA integrity_check == ok`。
- **更新后产物与校验和**：
  - `E:\cargo-target\release\anything-native-preview.exe`：SHA256 `81780F22DE436D083B71F67CBF79B596F3DD904E6FF030845D2F899084313609`
  - `.smoke/dist/Anything-GPUI-v0.9.0-preview.1-windows-x64.zip`（`14,943,993` bytes）：SHA256 `078AEFB4E27B1CD0FFC259A8F56CD829F7EC3424FF8094EB4B1FE7E4D4B44FA6`
  - `.smoke/dist/anything-downloader-extension.zip`（`178,391` bytes）：SHA256 `297B686FE0F1F6B10A77AF6FD983BE1CF5E207812D0F75587EEEBB45983D4801`
  - `.smoke/Anything-GPUI-full-windows-x64.zip`（`14,767,037` bytes）：SHA256 `9F9933520339F696272D9F5500B298A44F1B4401C1B62F01D9232C4222BEAA11`
  - `.smoke/Anything-GPUI-full-screenshots.zip`（15 张 PNG，`980,363` bytes）：SHA256 `F1E1286EBACFFE7ECFF936BBCBF2A5994C2B3E315A8A3E6BFB15C248EBBA6128`

## 2026-12-31 · 独立原生下载确认与进度弹窗（`popups.rs`）

在 `feature/gpui-0.9` 上新增真正的 GPUI 多窗口**下载确认弹窗**与**下载进度弹窗**，主窗口保持最小化/托盘隐藏时仍可自动唤起并完整操作，关闭弹窗不退出后台进程。未推送，未改动 `main` / 正式版 `v0.8.3`。

- **实现范围**：
  - `native-ui/src/service.rs`：新增 `SegSnap` 实时分段快照、`Record::segments` 与 `Service::drain_started()`（去重 `EngineEvent::Started`）；`upsert_authoritative` 在运行态保留分段信息、完成态补齐已写字节、排队/取消态清空。
  - `native-ui/src/popups.rs`（新）：
    - **独立确认下载弹窗（`ConfirmPopup`，`600×490`）**：浏览器扩展推送时自动弹出（无需打开主窗口），支持单文件改名、原生 `浏览...` 目录选择、按需 `探测大小`（`dl_net::probe::probe` 返回大小/MIME/断点续传标志）、`稍后下载`（暂停态）、多批排队、`Esc` / `X` 拒绝当前批次。
    - **独立下载进度弹窗（`ProgressPopup`，`640×520`）**：任务启动后自动唤起（主窗最小化时后台保持 10 Hz 推送、无弹窗时恢复 1 Hz 降频），含实时进度条、速度、ETA、8 线程分段进度条（默认折叠明细避免底边裁切，`展开分段` 可切换）、单任务限速页签、多任务切换标签及 `打开主界面` / `打开目录` / 暂停 / 恢复 / 取消（二步确认）/ 重试。
  - `native-ui/src/main.rs`、`bridge.rs`、`shell.rs`、`desktop.rs`、`prefs.rs`、`flows.rs`、`live.rs`：主窗口与子弹窗生命周期解耦（关主窗同步销毁子窗退出、关子窗保持主进程运行）、深浅主题实时联动、设置 `gpui_popup_progress` 持久化（桌面集成开关 `独立进度弹窗`，默认开）、详情页补 `独立进度窗` 入口、`live.rs` 删任务同步移除追踪项；同步微调深色 `Palette::muted` 至 `0x9aa8bf` 改善副标题对比度。
- **验证与多窗口 QA**：
  - `native-ui`：`cargo +1.100.1 fmt --check`、`rustfmt +1.100.1 --edition 2024 --check src/shell.rs`、`clippy --release --locked --all-targets -- -D warnings` 全部零警告通过；测试 **41 passed, 0 failed**（新增 2 项 `popups` 单测 + 1 项 `popup_probe_confirm_defer_and_started_progress_segments` 集成测试）。
  - `.smoke/d04/capture.py`（`01`–`13`）、`.smoke/d04/qa_dynamic.py`（`U01`–`U03`、`U06`、`U07`）均退出码 `0`、`demo.bin` 逐字节校验一致、SQLite 完整性正常、无 `AnythingGPUIpreview` 注册表残留。
  - `.smoke/d04/qa_popups.py`（主窗口先 `SW_MINIMIZE`）：经真实 HTTP 桥接 `POST /rpc` `task.confirm` 触发独立确认窗 → 点击 `探测大小` 显示 **`2.0 MB application/octet-stream 支持断点续传`** → 点击 `立即下载` 自动关闭确认窗并唤起进度窗（主窗口全程保持最小化）→ 抓取真实 **29%** 传输中截图（`255.7 KB/s`、`6s` ETA、8 段实时蓝色填充）→ 完成态 **100%** 并逐字节核验 `popup-demo.bin` → 关闭进度窗主进程仍存活 → 主窗优雅退出码 `0`，日志干净。
  - 独立只读 UI 复核（未读取源码）：首轮指出 `18` 下载过快抓成完成态及展开分段导致卡片底边裁切；调整默认折叠分段明细、加高进度窗至 `520` 并补 `.pb_6()`、禁用按钮透明度提至 `0.62`、按钮简写为 `稍后下载` 并放慢测试服务端后重抓复审，最终结论 **`通过`**（`16`–`19` 全部 `通过`）。
- **更新后产物与校验和**：
  - `E:\cargo-target\release\anything-native-preview.exe`：SHA256 `604B4F19E4BE276DCE1C88FE5A97A59D05A9879CF3134E3F3B5F4F8E98790D4E`
  - `.smoke/dist/Anything-GPUI-v0.9.0-preview.1-windows-x64.zip`（`15,156,477` bytes）：SHA256 `DECAE575AAB45D609737B5899EBAC839B81CADB44AEBE3FBED52B04E6F420EAB`
  - `.smoke/dist/anything-downloader-extension.zip`（`178,391` bytes）：SHA256 `297B686FE0F1F6B10A77AF6FD983BE1CF5E207812D0F75587EEEBB45983D4801`
  - `.smoke/Anything-GPUI-full-windows-x64.zip`（`14,979,521` bytes）：SHA256 `CC88E452CEAE3332F7EFD9EDEBE5A8F6C04DD73F959B7CFE6E3B70701DD6FBAD`
  - `.smoke/Anything-GPUI-full-screenshots.zip`（19 张 PNG，`1,106,319` bytes）：SHA256 `7696AF7B7A14990B346EE497A338E7834BF4BE50BBF7D83710B3900BA0565FF1`

## 2026-12-31 · 全面 UI/UX 精修（浮岛化详情面板、平滑矢量速率曲线与交互增强）

在 `feature/gpui-0.9` 上完成全面 UI/UX 精修批次，并按用户反馈将右侧任务详情改为**浮岛化卡片**、将独立进度弹窗“实时速率曲线”由方块柱状图改为真正的**平滑矢量曲线**。未推送，未改动 `main` / 正式版 `v0.8.3`。

- **界面与视觉精修**：
  - `native-ui/src/main.rs`、`shell.rs`：替换原 5 色块占位图标为官方嵌入 PNG 图标 `128x128.png`（`brand_logo()`）；新增语义红色危险按钮 `btn_danger`；侧栏切换筛选自动收起详情抽屉以恢复全宽列表；根层挂载浮层右键菜单；补齐快捷键 `Ctrl+L`（聚焦快速添加）、`Space`（暂停/恢复）、`Delete`（取消选中）、`Esc`（逐层关闭右键菜单/确认/页面/详情/提示/选择）。
  - `native-ui/src/list.rs`：新增单步顶部快速添加栏（回车立即下载或唤起确认弹窗）；列表行副标题显示文件大小，已完成行隐藏速度并将主操作改为一键 `打开目录`；支持复选框 `Shift` 范围多选与右键分组浮层菜单（危险操作前加分隔线）；**右侧任务详情改为浮岛化卡片**（四周 12px 画布留白、12px 圆角裁剪 `header`、细边框与 `shadow_lg()` 柔和阴影，与列表卡片底边对齐并微调列表圆角为 `8px`），展开时自动隐藏列表 `速度` 列防止截断。
  - `native-ui/src/ops.rs`、`flows.rs`、`capture.rs`：扁平化详情操作区、等宽右对齐 `重命名` / `更新链接` 按钮、统一 `.small()` 输入框与 `.overflow_y_scrollbar()` 滚动条。
  - `native-ui/src/popups.rs`：替换方块柱状图为 GPUI `canvas` + `PathBuilder` 绘制的**平滑三次贝塞尔矢量曲线**（单调水平切线防过冲、半透明蓝色面积填充、三条水平参考线与带光晕实时末端圆点，`SPARK_SAMPLES = 36`）；补齐 `ConfirmPopup` 的 `InputEvent::PressEnter`（兼容 IME）、`ProgressPopup` `完成后` 动作循环（`无操作` / `打开目录` / `自动关闭`）并增高窗口至 `640×560`。
- **设置持久化与交互体验**：
  - `native-ui/src/prefs.rs`、`desktop.rs`、`bridge.rs`：全局限速界面统一为 `KB/s`（兼容 SQLite `global_bps`）；托盘与关闭到托盘默认关闭并实时持久化；扩展桥接支持持久化复用随机 UUID 配对令牌、`重置令牌` 及 `启动时自动开启` 开关；`gpui_dark` / `gpui_compact` / `gpui_popup_progress` 实时持久化。
- **自动化验证与独立 UI 复核**：
  - `native-ui`：`cargo +1.100.1 fmt --check`、`rustfmt +1.100.1 --edition 2024 --check src/shell.rs`、`cargo +1.100.1 clippy --release --locked --all-targets -- -D warnings` 零警告通过；测试 **45 passed, 0 failed**（新增 `background_settings_defaults_and_bridge_token_persist`、`kb_to_bps_and_display_roundtrip`、`done_action_cycles_cleanly` 及 `sparkline_curve_points_handles_empty_single_and_peaks`）。
  - 全部 3 个 Windows QA 脚本（`.smoke/d04/capture.py`、`qa_dynamic.py`、`qa_popups.py`）退出码均为 `0`：`demo.bin` 与 `popup-demo.bin` 逐字节校验通过，`popup-demo.bin` 传输中主窗全程保持最小化并抓取 **58%** 平滑波形截图，SQLite 完整性正常，无 `AnythingGPUIpreview` 注册表残留，启动日志干净。
  - 独立只读 UI 复核（未读取源码）审阅 `01-list-done.png`、`02-details-ops.png`、`18-popup-progress-active.png`、`20-list-context-menu.png`，结论：**全部通过（4/4）**（无阻塞问题；记录两条不构成阻断的微小备注：占位文案末尾省略号与末端光晕贴近右侧内边距）。
- **更新后产物与校验和**：
  - `E:\cargo-target\release\anything-native-preview.exe`（`42,639,360` bytes）：SHA256 `5E071BC5238601C6E182590110D38A1BA3A3EEE7FACDBA7325A8829203C565D4`
  - `.smoke/dist/Anything-GPUI-v0.9.0-preview.1-windows-x64.zip`（`15,620,864` bytes）：SHA256 `3C2E025F7A36BDB7E26DC64EB3A66D454CC15D0866C2B42891D8BE83B5E5981E`
  - `.smoke/dist/anything-downloader-extension.zip`（`178,391` bytes）：SHA256 `297B686FE0F1F6B10A77AF6FD983BE1CF5E207812D0F75587EEEBB45983D4801`
  - `.smoke/Anything-GPUI-full-windows-x64.zip`（`14,759,363` bytes）：SHA256 `D34098F03325E96D586EA20C26DCDD0B4B8D8DFDFA30750D8030CD298AFE0DEA`
  - `.smoke/Anything-GPUI-full-screenshots.zip`（20 张 PNG，`1,223,556` bytes）：SHA256 `2738EE5466A2DF6749A35643957634FD7C85B67B955DA771210C90D8773A16A9`

## 2026-12-31 · 全面迁移至 `gpui-kit = "=1.2.0"`（组件、壳层、图标与动效）

在 `feature/gpui-0.9` 上将 `native-ui` 全面切换至 `gpui-kit = "=1.2.0"` 官方 `base` / `component` 组件、壳层与动效体系（未修改 `native-ui/Cargo.toml`、`crates/dl-*`、`src-tauri/*`），未推送，未改动 `main` / 正式版 `v0.8.3`。

- **壳层、组件与主题重构（13 个源码文件）**：
  - `native-ui/src/main.rs`：引入完整 `gpui-kit` 组件导入与 `UI_FONT`（`Microsoft YaHei UI`）/ `MONO_FONT`（`Consolas`）；资源注册切换为 `gpui_kit::assets::AllAssets`（修复部分 Lucide 图标空白）；主窗口与两类独立弹窗均以 `TitleBar::window_options()` 创建并由 `Root` 托管。
  - `native-ui/src/shell.rs`：`apply_app_theme` 在 `Theme::change` 后通过 `Theme::update` 同步完整深浅双主题品牌色令牌；统一封装 `field_input` / `field_input_compact` / `field_input_disabled`（`32px`/`30px` 高度、`cleanable(true)`、`13px`/`12.5px` 垂直居中）；替换手写按钮与右键浮层为官方 `Button` / `btn_icon` / `toast`；主壳层切换为 `TitleBar`（折叠按钮 + Logo + `Tag` + `Kbd` + 主题按钮）、可动画折叠 `Sidebar`（`Ctrl+B`、`SidebarMenu`/`SidebarFooter` + `Switch`）、`EffectTransition` 页面切换动画（基准模式自动跳过）与底部 `StatusBar`。
  - `native-ui/src/list.rs`、`flows.rs`、`ops.rs`、`live.rs`、`tools.rs`：`Checkbox`（支持 `indeterminate` 与 `Shift` 多选）、`Progress`、`Empty`、`Separator`、`TabBar::segmented()`（优先级）、原生 `.context_menu(...)` + `PopupMenuItem`（带 Lucide 图标、分隔线与危险项）；右侧浮岛化详情面板挂载 `EffectTransition` 滑入/淡入动效；状态标签改为柔和着色的 `Tag::color(ColorName::...)`。
  - `native-ui/src/prefs.rs`、`desktop.rs`、`capture.rs`、`net.rs`、`bridge.rs`：`TabBar::segmented()`（5 个设置页签、代理模式、冲突策略）、`Switch` 开关、`Alert` 警告/信息/错误条、按钮 `.loading()` 与 Lucide 图标、`MONO_FONT` 数值/地址/令牌显示。
  - `native-ui/src/popups.rs`：`ConfirmPopup`（`600×520`）与 `ProgressPopup`（`640×590`）均接入 `Root` + `TitleBar` + `field_input` + `TabBar::segmented()` + `Progress::large()` + `Alert` + `EffectTransition` + `Tag::color(...)`；平滑三次贝塞尔速率曲线增加 `pad_x = 10.0` 右侧光晕留白。
- **自动化验证与独立 UI 复核**：
  - `native-ui`：`cargo +1.100.1 fmt --check`、`rustfmt +1.100.1 --edition 2024 --check src/shell.rs`、`cargo +1.100.1 clippy --release --locked --all-targets -- -D warnings` 全部零警告通过；测试 **45 passed, 0 failed**。
  - 三个 Windows QA 脚本（`.smoke/d04/capture.py`、`qa_dynamic.py`、`qa_popups.py`）已同步新 `TitleBar`/`Sidebar`/`TabBar` 坐标及实心按钮矩形匹配，全部退出码 `0`：`demo.bin` 与 `popup-demo.bin` 逐字节校验一致，弹窗流程中主窗全程保持最小化（**58%** 平滑速率曲线截图），双实例锁（GUI 提示 + CLI 退出码 `2`）、`max_concurrent=2` 持久化与 SQLite `integrity_check == ok` 均通过，无 `AnythingGPUIpreview` 注册表残留，所有启动日志干净。
  - 独立只读 UI 复核（`47f954a6-79f8-40b9-92ea-c6ada1e7d5af`，未读取源码）逐张审阅全部 20 张 `.smoke/d04/*.png`（`01`–`20`）：结论 **`PASS（20/20 通过，0 阻断项）`**；记录不阻断发布的轻微建议项（`代理模式` 内联分段条拉满宽度、窄视口/弹窗长路径紧贴清除 `×`、双实例可考虑顶部 `Alert`、浅色侧栏底关态 `Switch` 对比度、`全局限速` 输入宽度、`停止桥接` 语义图标、`860×540` 可滚动列表滚动条提示），留待后续微调。
- **更新后产物与校验和**：
  - `E:\cargo-target\release\anything-native-preview.exe`（`44,310,016` bytes）：SHA256 `4998B06712AA193D2223ED596DE302D36CA690DC41A79DB1319FA359F6F0D98E`
  - `.smoke/dist/Anything-GPUI-v0.9.0-preview.1-windows-x64.zip`（`16,304,043` bytes）：SHA256 `76F2F6B755326CBBD2E88A4B42BF71CE8ECD0A555A5CD335BFA9CB12BBC6256E`
  - `.smoke/dist/anything-downloader-extension.zip`（`178,391` bytes）：SHA256 `297B686FE0F1F6B10A77AF6FD983BE1CF5E207812D0F75587EEEBB45983D4801`
  - `.smoke/Anything-GPUI-full-windows-x64.zip`（`16,304,043` bytes）：SHA256 `76F2F6B755326CBBD2E88A4B42BF71CE8ECD0A555A5CD335BFA9CB12BBC6256E`
  - `.smoke/Anything-GPUI-full-screenshots.zip`（20 张 PNG，`1,364,585` bytes）：SHA256 `7659D4EBCA5FE606155FC4DFD426210FDA5A570A0F9141735C2FFAC9AAEED1BC`

## 2026-12-31 · 彻底完成 `gpui-kit = "=1.2.0"` 迁移（`theme.json`、单层 `Root`、零 `Palette` 残留）

在 `feature/gpui-0.9` 上彻底移除自建 `Palette`、手写 `rgb(p.xxx)` / `rgb(0x...)` / `rgba(...)` 以及双层 `Root::new(...)`，将 `native-ui` 全部 14 个 UI 源码文件与嵌入式主题定义（`native-ui/src/theme.json`）切换为 `gpui-kit = "=1.2.0"` 原生体系（`native-ui/Cargo.toml`、`crates/dl-*`、`src-tauri/*`、`main` 均未改动，未推送）。

- **主题与根容器重构**：
  - `native-ui/src/theme.json`（新）：完整的 `ThemeSet` 嵌入式定义（`Anything Light` 与 `Anything Dark`），含字号（`13px` / `12px`）、圆角（`7` / `12`）、阴影与全部组件颜色令牌（浅色 `switch.background` 加深至 `#94a3b8`），并新增单测 `tests::theme_json_parses_light_and_dark_defaults`。
  - `native-ui/src/main.rs`、`shell.rs`、`popups.rs`：启动时调用 `init_app_theme` 注册 `theme.json` 至 `ThemeRegistry` 并同步 `Theme::update`；主窗口及两个独立弹窗均直接由 `gpui_kit::open_window` 托管**单层 `Root`**（移除全部内层 `Root::new(...)` 与临时 `Arc<Mutex<Option<...>>>` 槽位）；删除 `struct Palette` / `Palette::of`。
- **全量组件收口与 Bug 修复**：
  - `shell.rs`、`live.rs`、`list.rs`、`ops.rs`、`flows.rs`、`prefs.rs`、`desktop.rs`、`capture.rs`、`net.rs`、`bridge.rs`、`popups.rs`、`tools.rs`、`network.rs`：卡片统一迁移至 `GroupBox::fill()`（`panel_box`），表单统一迁移至 `v_form()` / `field()` / `Label`，任务取消与移除确认统一迁移至原生 `AlertDialog`（`ButtonVariant::Danger`），关于页与进度弹窗指标迁移至 `DescriptionList`，并发/分片步进器迁移至原生 `NumberInput`，双实例锁定提示增加顶部 `Alert::warning` 横幅，`停止桥接` 改用 `LucideIcon::CircleStop`，长路径输入框移除 `.cleanable(true)`（`path_input`），全局限速框收窄为 `196px` 并加 `KB/s` 后缀，`prefs-tabs` 与 `prefs-proxy-mode` 贴合内容宽度，速率曲线改用 `cx.theme().primary` / `cx.theme().chart_grid` + `.opacity(...)`。
  - **`prefs.rs` 真实缺陷修复**：`gpui-base 1.2.0` 的 `NumberInput` 步进使用 `replace_text_in_range_silent` 而不触发 `InputEvent::Change`，导致点击 `+`/`-` 后保存仍读取旧值；现已在 `save_settings` 中直接解析并校验 `limit_input`（1–16）与 `seg_input`（1–32）。
- **静态审计与自动化验证**：
  - 静态残留扫描（`struct Palette|Palette::of|rgb\(p\.|Root::new`）：**0 匹配**；UI 源码无 `rgb(0x...)` / `rgba(...)`。
  - `native-ui`：`cargo +1.100.1 fmt --check`、`rustfmt +1.100.1 --edition 2024 --check src/shell.rs src/list.rs src/flows.rs src/tools.rs src/network.rs`、`cargo +1.100.1 clippy --release --locked --all-targets -- -D warnings` 全部零警告通过；测试 **46 passed, 0 failed, 0 ignored**；`cargo +1.100.1 build --release --locked` 通过。
  - 三套 Windows QA 脚本全部退出码 `0`：
    - `capture.py`（已限制 `click_blue` 最大宽度 `260px` 并校准新坐标）：`01`–`13`、`20` 刷新完成，`demo.bin` 逐字节校验一致，`03-sniff-live.png` 正确发现 4 条本地资源，无 `AnythingGPUIpreview` 注册表残留，日志干净。
    - `qa_popups.py`：`16`–`19` 刷新完成（校准 `探测大小` 坐标），显示 **`2.0 MB` / `application/octet-stream` / `支持断点续传`**，主窗全程保持最小化，**58%** 平滑曲线与 `popup-demo.bin` 逐字节校验通过，关闭弹窗不退出进程，日志干净。
    - `qa_dynamic.py`（校准 `NumberInput` `+` 按钮实测坐标）：`U01` 多分辨率深浅主题、`U02+U03` 万条滚动/搜索/快捷键、`U06` `max_concurrent=2` 持久化重载、`U07` 双实例锁（顶部 `Alert::warning` + CLI 退出码 `2`）及 SQLite `integrity_check == ok` 全部通过，日志干净。
- **独立只读 UI 复核**：
  - 独立审查员 `47f954a6-79f8-40b9-92ea-c6ada1e7d5af`（未读取源码）逐张审阅全部 20 张 `.smoke/d04/*.png`（`01`–`20`）：结论 **`PASS（20/20 通过，阻断项：0）`**；上轮 7 条建议中 6 条改动项全部验证通过，第 7 条（`14-min-860x540` 自动隐藏滚动条）属可接受的默认交互风格。
  - 诚实记录未覆盖/非阻塞备注：本批 20 张截图未包含 `AlertDialog` 打开态画面；非阻塞轻微建议包括 `06-settings-proxy.png` 禁用输入框背景在纯主题默认下灰底偏淡、`12`/`16`/`17` 单行长路径常规右边缘裁切、`NumberInput` 宽度略宽、`15` 顶部与底栏提示文本重复及 `20` 菜单与副标题间距略紧凑（约 3–4px）。
- **更新后产物与校验和**：
  - `E:\cargo-target\release\anything-native-preview.exe`（`44,667,392` bytes）：SHA256 `5A61581E195132612F352E490FD4CB2B445E885641566B099873069F50A3D519`
  - `.smoke/dist/Anything-GPUI-v0.9.0-preview.1-windows-x64.zip`（`16,416,742` bytes）：SHA256 `652763B2EFBC88B4C54073DAA56DAEDCDFD29965A2022122CC4CC663343F17CB`
  - `.smoke/dist/anything-downloader-extension.zip`（`178,391` bytes）：SHA256 `297B686FE0F1F6B10A77AF6FD983BE1CF5E207812D0F75587EEEBB45983D4801`
  - `.smoke/Anything-GPUI-full-windows-x64.zip`（`16,416,742` bytes）：SHA256 `652763B2EFBC88B4C54073DAA56DAEDCDFD29965A2022122CC4CC663343F17CB`
  - `.smoke/Anything-GPUI-full-screenshots.zip`（20 张 PNG，`1,367,093` bytes）：SHA256 `89572FE78CB182DF4EBC4C23E93FC641EA17E059F58B8337A108C9394E6CBF22`

## 2026-12-31 · 业务能力补齐、剩余 `gpui-kit` 原生组件与多窗口 `Esc` 隔离修复

在 `feature/gpui-0.9` 上补齐 `v0.8.3` 核心业务能力、迁移剩余 `gpui-kit = "=1.2.0"` 原生组件、完成上轮 UI 细节打磨并修复多窗口 `Esc` 误关问题（`crates/dl-*`、`src-tauri/*`、`main` 均未改动，未推送）。

- **新增业务能力与系统集成**：
  - `native-ui/src/remote.rs`（新）、`Cargo.toml` / `Cargo.lock`、`prefs.rs`、`engine_tests.rs`：接入 `dl-remote`（仅在锁文件增量引入 `dl-remote` 与 `qrcode` 共 +19 行），默认关闭、`Drop` 停服，提供随机 8 位 hex 令牌、重置令牌、SVG 二维码、`Clipboard` 复制地址及持久化（`remote_enabled` / `remote_port` / `remote_token`），并新增 `remote_server_enforces_token_and_enqueues_task` 集成测试。
  - `native-ui/src/desktop.rs`、`ops.rs`、`shell.rs`、`popups.rs`：补齐文件精准定位（`explorer.exe /select` / `open -R`，拒绝相对目录与路径穿越）、Windows `ITaskbarList3` COM 任务栏进度（桶去重并在 `Drop` 清零释放）、后台完成/失败通知（`Shell_NotifyIconW` `NIF_INFO` + 应用内 toast，`gpui_notify` 默认开启）、`open_logs_dir`（关于页 `打开日志目录`）。
  - `native-ui/src/capture.rs`、`net.rs`：新增 `站点解析`（复用 `dl_engine::site_adapt::inspect_site_url`，支持 `Files`/`Playlist`/`FallbackYtdlp` 与校验和/镜像/子目录透传）及网络诊断第 4 张卡片 `站点加速镜像测速（GitHub / Hugging Face）`（`probe_site_mirrors` + 排序单测）。
- **剩余 `gpui-kit = "=1.2.0"` 原生组件与视觉打磨**：
  - `native-ui/src/popups.rs`：`AreaChart`（`linear_gradient`、`natural()`、`h(px(72.0))`、`appear(false)`、tooltip）替换手写 `canvas`+`PathBuilder` 速率曲线；分段明细改用 `Collapsible`；`speed_series_normalizes_empty_single_and_multi` 替换原 `sparkline_curve_points` 测试。
  - `native-ui/src/flows.rs`、`capture.rs`、`ops.rs`、`prefs.rs`、`theme.json`、`shell.rs`：接入 `Collapsible`（新建高级选项）、`Pagination`（站点/嗅探分页）、`Clipboard`（SHA-256 与远程地址复制）、`Link`（关于页仓库链接）；`theme.json` 补齐 `"link"` 与 `"overlay"` 遮罩色（浅色 `#0f172a40` / 深色 `#00000073`）；代理禁用态改用 `cx.theme().secondary` 底色，`NumberInput` 收窄至 `108px`，顶部 `Alert::warning` 激活时底栏去重显示 `存在告警提示（见顶部横幅）`。
- **多窗口 `Esc` 隔离修复**：
  - `cx.observe_keystrokes` 在 GPUI 中为应用全局监听且回调传入当前聚焦窗口。已在 `MainView`（`shell.rs`）、`ConfirmPopup` 与 `ProgressPopup`（`popups.rs`）中增加 `own_win = window.window_handle().window_id()` 守卫，避免在主窗按 `Esc` 关闭 `AlertDialog` 时误销毁主窗（`ProgressPopup` 同时优先关闭内部活动对话框）。
- **静态审计、自动化验证与独立 UI 复核**：
  - 静态残留扫描（`struct Palette|Palette::of|rgb\(p\.|Root::new`）：**0 匹配**；`git diff --check` 通过；`E:\cargo-target\release\anything-native-preview.exe` 构建时间晚于全部修改源文件。
  - `native-ui`：`cargo +1.100.1 fmt --check`、`rustfmt +1.100.1 --edition 2024 --check src/shell.rs src/list.rs src/flows.rs src/tools.rs src/network.rs`、`cargo +1.100.1 clippy --release --locked --all-targets -- -D warnings` 全部零警告通过；`cargo +1.100.1 test --release --locked` **50 passed, 0 failed, 0 ignored**。
  - 三套 Windows QA 脚本全部退出码 `0`：`capture.py`（新增 `21-alert-dialog.png`，`AlertDialog` 按 `Esc` 正常关闭且主窗存活、`demo.bin` 逐字节一致）、`qa_popups.py`（`popup-demo.bin` 逐字节一致、主窗全程最小化展示原生 `AreaChart` 58% 曲线、关弹窗不退进程）、`qa_dynamic.py`（`U01`/`U02+U03`/`U06` `max_concurrent=2` 持久化重载、`U07` 双实例锁 CLI 退出码 `2`、SQLite `integrity_check == ok`），全程无 `AnythingGPUIpreview` 注册表残留、日志干净。
  - 独立只读 UI 审查员 `47f954a6-79f8-40b9-92ea-c6ada1e7d5af` 审阅全部 **21** 张 `.smoke/d04/*.png`（`01`–`21`）：结论 **`PASS（21/21 通过，阻断项：0）`**。
  - 诚实记录非阻塞建议与未截屏交互态：`09` 关于页 `尚未检查` 位于 `打开日志目录` 右侧可考虑调序；`08` 远程卡片同时显示 `已停止` 标签与 `已关闭` 开关文案；`04`/`13` 第 4 张卡片按钮为描边风格（前 3 张为实心主蓝）；`12`/`16`/`17` 窄输入框单行长路径右边缘轻微裁切与 `20` 菜单间距约 3–4px；二维码 SVG 展开态、多页 `Pagination`、`Collapsible` 展开态及 `Esc` 关闭后过渡画面暂未单独留存截图。
- **更新后产物与校验和**：
  - `E:\cargo-target\release\anything-native-preview.exe`（`45,588,992` bytes）：SHA256 `6DAAAD8943FFE5D8C7DBA0EEF76B3C00AF0AAD2ED17804B322BC0D854825443B`
  - `.smoke/dist/Anything-GPUI-v0.9.0-preview.1-windows-x64.zip`（`16,764,213` bytes）：SHA256 `E05D48D5E3350CA1B1D5DF84360151263B6FDA9A007A48EDA590FDE6587D6C11`
  - `.smoke/dist/anything-downloader-extension.zip`（`178,391` bytes）：SHA256 `297B686FE0F1F6B10A77AF6FD983BE1CF5E207812D0F75587EEEBB45983D4801`
  - `.smoke/Anything-GPUI-full-windows-x64.zip`（`16,764,213` bytes）：SHA256 `E05D48D5E3350CA1B1D5DF84360151263B6FDA9A007A48EDA590FDE6587D6C11`
  - `.smoke/Anything-GPUI-full-screenshots.zip`（21 张 PNG，`1,535,575` bytes）：SHA256 `2AD98A16D9EE46D55371CD18BA86713D9FC5793B1CB755EAA64014E2B3A50FB9`

## 2026-12-31 · UI 微调、Linux CI 加固、隔离版 NSIS 预览安装器与全交互态验收

在 `feature/gpui-0.9` 上完成 3 项 UI 细节微调、非 Windows CI 守卫与 Linux 依赖补齐、隔离版 Windows NSIS 预览安装器（仅编译校验，未运行安装器）以及全部未截屏交互态与中文 `WM_CHAR` 过滤验收（`crates/dl-*`、`src-tauri/*`、`native-ui/Cargo.toml`、`native-ui/Cargo.lock`、`main` 均未改动，未推送）。

- **源码微调与跨平台守卫**：
  - `native-ui/src/net.rs`：网络诊断第 4 张卡片 `检测镜像延迟` 按钮统一为实心主蓝，与上方 3 张卡片一致。
  - `native-ui/src/remote.rs`：远程添加开关标签改为 `启用服务`，消除与左侧 `运行中` / `已停止` 标签的文案重复。
  - `native-ui/src/prefs.rs`：关于页 `尚未检查` 紧贴 `检查最新稳定版` 右侧（未检查态弱化为次要文字色），`打开日志目录` 右对齐独立分区。
  - `native-ui/src/desktop.rs`：为 `reveal_target_path` 补齐 `#[cfg_attr(not(any(target_os = "windows", target_os = "macos", test)), allow(dead_code))]`，并移除非 Windows 模块顶层未使用的 `reveal_target_path` 导入（改为 macOS 块内直接调用 `super::reveal_target_path`）。
- **隔离版 Windows NSIS 预览安装器与跨平台 CI**：
  - `scripts/gpui-installer.nsi`（新，纯 ASCII）：`Unicode True`、LZMA 固实压缩、`RequestExecutionLevel user`、简体中文/英文双语；安装至 `%LOCALAPPDATA%\Programs\Anything Downloader GPUI Preview`、独立卸载键 `HKCU\...\Uninstall\AnythingGPUIpreview`，卸载保留用户下载目录与 SQLite 数据目录并仅清理 `AnythingGPUIpreview` 自启值。
  - `scripts/package-gpui.ps1`：新增 `-SkipInstaller` / `-RequireInstaller`，通过 `PATH`、`$env:LOCALAPPDATA\tauri\NSIS` 及标准 `Program Files` 定位 `makensis.exe`（无硬编码个人路径），校验生成文件大小与 `VersionInfo` 并写入 `SHA256SUMS.txt` 与 `gpui-preview-manifest.json`。
  - `.github/workflows/gpui-ci.yml`：触发路径纳入 `scripts/package-gpui.ps1` 与 `scripts/gpui-installer.nsi`；补齐 Linux `gpui-pre-linux` 编译依赖（`libxkbcommon-x11-dev`、`libwayland-dev`、`libxcb-shape0-dev`、`libxcb-xfixes0-dev`、`libfreetype6-dev`）；Windows 打包改为调用 `scripts/package-gpui.ps1 -OutDir dist -SkipBuild` 并按平台上传产物。
- **自动化验证与全交互态 QA**：
  - `native-ui`：`cargo +1.100.1 fmt --check`、`rustfmt +1.100.1 --edition 2024 --check src/shell.rs`、`clippy --release --locked --all-targets -- -D warnings` 全部零警告通过；`test --release --locked` **50 passed, 0 failed, 0 ignored**；`build --release --locked` 通过；静态残留扫描（`struct Palette|Palette::of|rgb\(p\.|Root::new`）**0** 匹配。
  - 三套 Windows QA 脚本全部退出码 `0`（共 **25** 张新鲜 PNG，无 `AnythingGPUIpreview` 注册表残留、日志干净）：
    - `capture.py`（模拟页扩至 12 条资源形成 2 页 `Pagination`）：`demo.bin` 逐字节一致、`AlertDialog` `Esc` 关闭（`diff=0.754`）、`25-sniff-pagination-p1.png`（第 1/2 页底部第 8–10 项）、`24-sniff-pagination-p2.png`（第 2/2 页剩余 2 项，`diff=0.072`）、`23-remote-qr-active.png`（开启后 `116×116` SVG 二维码清晰渲染并干净停止，`on=0.087`/`off=0.016`）、`22-create-collapsible.png`（`diff=0.019`）。
    - `qa_popups.py`：`popup-demo.bin` 逐字节一致、主窗全程最小化展示 58% `AreaChart` 曲线、关弹窗进程存活。
    - `qa_dynamic.py`：`U01` 多尺寸深浅主题、`U02+U03`（`scroll=0.152 search=0.122 clear=0.053 zh=0.044 btn_new=0.059 esc=0.104`，验证 UTF-16 中文 `WM_CHAR` `"镜像"` 过滤）、`U06` `max_concurrent=2` 持久化重载、`U07` 双实例锁（CLI 退出码 `2`）及 SQLite `integrity_check == ok`。
- **独立只读 UI 复核**：
  - 独立审查员 `1951456f-7ce1-423d-8a39-d86ef61738ee`（未读取源码）审阅本轮 13 张关键与回归截图：首轮 12/13 通过、提出 1 项证据阻断（`03-sniff-live.png` 首屏未滚至分页栏）；补抓 `25-sniff-pagination-p1.png` 复核后最终结论 **`PASS（14/14 通过，阻断项：0）`**。
  - 诚实记录非阻塞轻微建议：`03` 首屏无常显滚动条提示（分页条位于第 1 页底部）、`<`/`>` 箭头禁用态边框偏克制、`22` 折叠摘要分割线宽度未铺满、`18` `展开分段` 文案、`12 条` vs `12 项` 量词统一、`21` 模态遮罩未覆盖侧栏/标题栏、`08` 注册表键名文案略技术化、`23` 描述文案精简与 `12` 窄窗长路径常规截断。
- **更新后产物与校验和**（安装器仅编译校验，未执行）：
  - `E:\cargo-target\release\anything-native-preview.exe`（`45,590,016` bytes）：SHA256 `6C43D86E4994A7FAF6E6AE4360B42ED94718ACB6829FB1A491E31BED2AE2AB2D`
  - `.smoke/dist/Anything-GPUI-v0.9.0-preview.1-windows-x64.zip`（`16,764,568` bytes）：SHA256 `BA35318A743F9DADD373E18430533053EDC6F082945016DC9D22DC8091F87886`
  - `.smoke/dist/Anything-GPUI-v0.9.0-preview.1-windows-x64-setup.exe`（`11,013,381` bytes，NSIS LZMA 23.9%，`ProductName=Anything Downloader (GPUI Preview)`，`FileVersion=0.9.0-preview.1`）：SHA256 `42C854DA9F24965B2DF8DCDB12BE4E3DC749E69F66647BBC4EFC05A191D74043`
  - `.smoke/dist/anything-downloader-extension.zip`（`178,391` bytes）：SHA256 `297B686FE0F1F6B10A77AF6FD983BE1CF5E207812D0F75587EEEBB45983D4801`
  - `.smoke/Anything-GPUI-full-windows-x64.zip`（`16,764,568` bytes）：SHA256 `BA35318A743F9DADD373E18430533053EDC6F082945016DC9D22DC8091F87886`
  - `.smoke/Anything-GPUI-full-screenshots.zip`（25 张 PNG，`1,877,156` bytes）：SHA256 `B1C0A68874B2FB22952B2A8E75AA36CBF2DBB440B83D51A576EEEF2D9B2840F7`

## 2026-12-31 · 扩展便捷命令对齐、首屏可见分页与像素级 UI 打磨

在 `feature/gpui-0.9` 上补齐 `open_extension_dir` / `open_extension_doc` 两项扩展便捷能力并完成 7 处精细 UI/UX 对齐优化（`crates/dl-*`、`src-tauri/*`、`native-ui/Cargo.toml`、`native-ui/Cargo.lock`、`main` 均未改动，未推送）。

- **源码对齐与细节打磨**：
  - `native-ui/src/bridge.rs`：精简停用态徽标为 `已停止`；在扩展页底部新增 `扩展包与安装指南` 卡片（不改变上方桥接按钮坐标），含 `定位扩展包 / 目录`（优先精准定位同目录 `anything-downloader-extension.zip`，回退 `extension/` 目录）、`打开本地教程`（优先 `docs/EXTENSION-INSTALL.md`，回退 `README.md`）与 `在线安装文档` `Link`，并新增单测 `find_extension_helpers_locate_bundle_and_doc`。
  - `native-ui/src/capture.rs`：在嗅探/播放列表/站点解析头部新增 `render_top_pager`（多页时首屏显示 `第 x/y 页` 蓝色标签与紧凑翻页按钮），底部改为非 compact 带页码 `Pagination` 并统一量词为 `条`。
  - `native-ui/src/flows.rs`：`Collapsible` 展开区 `adv_body` 与 `mode_row` 补 `.w_full()` 修复半宽分割线，真实模式下摘要改为 `启动模式：...（分段数沿用全局设置）`，折叠按钮补上下箭头图标。
  - `native-ui/src/ops.rs`：详情页 `重命名` 与 `更新链接` 按钮等宽调整为 `96px`，两行输入框右缘像素级对齐。
  - `native-ui/src/list.rs`：进度列宽由 `104px` 调整为 `110px`，百分比宽 `38px` 并右对齐（`66 + 6 + 38 = 110`）。
  - `native-ui/src/popups.rs`：进度弹窗分段按钮明确为 `分段明细` / `收起明细` 并附折叠箭头图标。
  - `native-ui/src/remote.rs`、`desktop.rs`：`stop_remote` 同步更新底栏 `self.notice = "局域网远程添加已停止"`，开启态描述文案移除重复端口号并在正常运行态隐藏重复 `r.status` 行；`开机自启` 旁改用友好提示 `独立预览自启项` + `不影响正式版`。
- **自动化验证与独立 UI 复核**：
  - `native-ui`：`cargo +1.100.1 fmt --check`、`rustfmt +1.100.1 --edition 2024 --check src/shell.rs`、`clippy --release --locked --all-targets -- -D warnings` 全部零警告通过；`test --release --locked` **51 passed, 0 failed, 0 ignored**；`build --release --locked` 通过；静态残留扫描 **0** 匹配。
  - 三套 Windows QA 脚本（`capture.py`、`qa_popups.py`、`qa_dynamic.py`）全部退出码 `0`：25 张 PNG 全新鲜，`demo.bin` / `popup-demo.bin` 逐字节一致，`AlertDialog` `Esc` 关闭（`diff=0.754`），`U02+U03` 含 `ctrl_n=0.053` 与 UTF-16 中文 `WM_CHAR` `"镜像"` 过滤（`zh=0.044`），SQLite `integrity_check == ok`，无 `AnythingGPUIpreview` 注册表残留，日志干净。
  - 独立只读审查员 `26577deb-defd-45b3-a0fb-c32e535b976a`（未读取源码）逐张审阅 13 张受影响截图：结论 **`PASS（13/13 通过，阻断项：0）`**，7 项核验全通过。
  - 诚实记录剩余非阻塞 UI 优化建议：中优先——`24`/`25` 底部分页按钮默认为英文 `Previous`/`Next`（已核实 `gpui-component-1.2.0` 内置 `zh-CN` 语言包，调用 `set_locale("zh-CN")` 即可中文化）；低优先——当前页码圆形描边偏弱、`10`/`11` 全/半角冒号混用、`23` 底栏仍带端口号、`22` 双 `返回列表` 与默认目录重复提示、`18` 分段槽位细分隔线、`01`/`14` 进度条到百分比间距与 `03` 首屏自动隐藏滚动条。
- **更新后产物与校验和**（安装器仅编译校验，未执行）：
  - `E:\cargo-target\release\anything-native-preview.exe`（`45,658,112` bytes）：SHA256 `4E5D427B67FC0B018CD3E54F6852533BB1D7E6FBE5FC8BCE8916A7635417096C`
  - `.smoke/dist/Anything-GPUI-v0.9.0-preview.1-windows-x64.zip`（`16,778,681` bytes）：SHA256 `5E8E2E9A1DD7005D29AF5D106EF1A8242AE28F570C5BB90D6EDE38703589E6F5`
  - `.smoke/dist/Anything-GPUI-v0.9.0-preview.1-windows-x64-setup.exe`（`11,004,455` bytes，NSIS LZMA 23.9%）：SHA256 `1DB167F10ED3CCF3AD169DBF361FAAB62EB0BDE4D40B6BE40E028F9FB0162305`
  - `.smoke/dist/anything-downloader-extension.zip`（`178,391` bytes）：SHA256 `297B686FE0F1F6B10A77AF6FD983BE1CF5E207812D0F75587EEEBB45983D4801`
  - `.smoke/Anything-GPUI-full-windows-x64.zip`（`16,778,681` bytes）：SHA256 `5E8E2E9A1DD7005D29AF5D106EF1A8242AE28F570C5BB90D6EDE38703589E6F5`
  - `.smoke/Anything-GPUI-full-screenshots.zip`（25 张 PNG，`1,910,107` bytes）：SHA256 `6191AC5047548BD095AF3F394434419F631DB58920B45A894D5572212567B45D`

## 2026-12-31 · 启用 `gpui-component` 简体中文语言包与最后 6 处 UI 精细收尾

在 `feature/gpui-0.9` 上启用 `gpui_kit::component::set_locale("zh-CN")` 并完成 6 处细节打磨（`crates/dl-*`、`src-tauri/*`、`native-ui/Cargo.toml`、`native-ui/Cargo.lock`、`main` 均未改动，未推送）。

- **源码收尾（6 个文件）**：
  - `native-ui/src/main.rs`：在 `gpui_kit::init(cx)` 后调用 `gpui_kit::component::set_locale("zh-CN")`，启用 `gpui-component-1.2.0` 内置简体中文语言包，底部分页按钮自动显示 `< 上一页` / `下一页 >`。
  - `native-ui/src/bridge.rs`：将 `仅监听` 与 `127.0.0.1:14371`、`令牌：` 与脱敏值各自紧耦合（`gap(px(2.0))`），消除外层 `gap` 拉宽问题。
  - `native-ui/src/remote.rs`：开启态 `self.notice` 精简为 `"局域网远程添加已开启"`，不再在底栏重复端口号。
  - `native-ui/src/flows.rs`：新建页仅在保存目录为空时显示 `"留空默认保存到：..."`；移除底部重复的 `返回列表` 按钮（保留右上角入口与 `Esc`）。
  - `native-ui/src/popups.rs`：8 线程分段进度条外层底色改为 `cx.theme().background`、`gap(px(2.0))`，呈现清晰白色细分隔线。
  - `native-ui/src/list.rs`：进度列宽调为 `114px`、进度条加长至 `76px`、间距收紧至 `4px`、百分比宽 `34px` 右对齐。
- **自动化验证与独立 UI 复核**：
  - `native-ui`：`cargo +1.100.1 fmt --check`、`rustfmt +1.100.1 --edition 2024 --check src/shell.rs`、`clippy --release --locked --all-targets -- -D warnings` 全部零警告通过；`test --release --locked` **51 passed, 0 failed, 0 ignored**；`build --release --locked` 通过；静态残留扫描 **0** 匹配。
  - 三套 Windows QA 脚本（`capture.py`、`qa_popups.py`、`qa_dynamic.py`）全部退出码 `0`：25 张 PNG 全新鲜，`demo.bin` / `popup-demo.bin` 逐字节一致，`AlertDialog` `Esc` 关闭（`diff=0.754`），`ctrl_n=0.053`，中文 `WM_CHAR` `"镜像"` 过滤（`zh=0.044`），SQLite `integrity_check == ok`，无 `AnythingGPUIpreview` 注册表残留，日志干净。
  - 独立只读审查员 `1bbd1dea-48ab-45ef-8ed9-0ff8fbc97709`（未读取源码）逐张核验 9 张受影响截图：结论 **`PASS（9/9 通过，阻断项：0）`**（底部分页全中文 `< 上一页` / `下一页 >`，7 条 `2px` 白色分段分隔线清晰，`23` 底栏去端口，`22` 单处 `返回列表` 且无重复路径，`14` 全部 `%` 右缘零偏差对齐于 `x=838`）。
  - 诚实记录剩余轻微非阻塞建议：`01` 跨页切回列表时瞬态 Toast 可能短暂位于右上角、`10`/`11` 全角冒号自然间距微调、`18` 空段轨道分隔对比度、`01` 宽屏进度列留白、`22` 重复链接按钮交互说明。
- **更新后产物与校验和**（安装器仅编译校验，未执行）：
  - `E:\cargo-target\release\anything-native-preview.exe`（`45,662,208` bytes）：SHA256 `9115F709DB4F753DC0EC8E4664C1B682E909AC6A4606F9A168BE2432912137D8`
  - `.smoke/dist/Anything-GPUI-v0.9.0-preview.1-windows-x64.zip`（`16,778,812` bytes）：SHA256 `38DADEFB36AEF346595B81A911787DA846C83626986B30854FB880DB06CB2DA3`
  - `.smoke/dist/Anything-GPUI-v0.9.0-preview.1-windows-x64-setup.exe`（`11,006,021` bytes，NSIS LZMA 23.9%）：SHA256 `4B9D9A81B172312F0FD0A2F70D17CB8C567973A2EE992F9BCB92E6AC410249C0`
  - `.smoke/dist/anything-downloader-extension.zip`（`178,391` bytes）：SHA256 `297B686FE0F1F6B10A77AF6FD983BE1CF5E207812D0F75587EEEBB45983D4801`
  - `.smoke/Anything-GPUI-full-windows-x64.zip`（`16,778,812` bytes）：SHA256 `38DADEFB36AEF346595B81A911787DA846C83626986B30854FB880DB06CB2DA3`
  - `.smoke/Anything-GPUI-full-screenshots.zip`（25 张 PNG，`1,903,748` bytes）：SHA256 `C6A35B60D3077739301E6355EEC99F1270A39E73E5F25430ED7CA059C98C6B75`

## 2026-12-31 · 跨平台原生桌面能力、签名更新暂存验签、Toast 锚点修正与全仓回归

在 `feature/gpui-0.9` 上补齐跨平台原生文件选择器/自启动/通知与 Linux D-Bus 文件定位，打通 `updater.rs` 官方签名清单检查与带进度暂存验签下载，修正 Toast 位置与底边距（悬浮于状态栏上方 `12px`），并跑通全仓既有回归（`crates/dl-*`、`src-tauri/*`、`native-ui/Cargo.toml`、`native-ui/Cargo.lock`、`main` 均未改动，未推送）。

- **跨平台原生桌面能力（零新增依赖）**：
  - `native-ui/src/desktop.rs`、`flows.rs`、`prefs.rs`、`popups.rs`：新增跨平台 `prompt_folder` / `prompt_exe` / `prompt_json_open` / `prompt_json_save`（Windows 保持 `rfd`，非 Windows 走 GPUI `prompt_for_paths` / `prompt_for_new_path`），移除全部 `cfg!(target_os = "windows")` 选择器按钮限制；拆分 `TRAY_SUPPORTED` / `AUTOSTART_SUPPORTED`，实现 macOS LaunchAgent plist（XML 转义）与 Linux XDG `.desktop`（`Exec` 转义）隔离自启并新增单测 `cross_platform_autostart_files_escape_and_roundtrip`；补充 macOS `osascript`（`on run argv` 防注入）/ Linux `notify-send` 原生通知及 Linux `dbus-send` `FileManager1.ShowItems` 文件定位（失败回退 `open::that`）。
- **签名更新暂存验签与 Toast 修正**：
  - `native-ui/src/updater.rs`、`prefs.rs`：移除全部 6 处 `allow(dead_code)`，新增 `current_platform_key`、`is_newer_version`（含 SemVer 单测 `semver_comparison_handles_stable_and_preview_versions`）、`check_update`（优先按代理请求 `latest.json` 并校验下载 URL 白名单，缺省回退 GitHub Release API）及 `download_and_verify_staging_with_progress`；关于页按需显示下载进度条、`下载并验签 vX.Y.Z` 与 `定位已验签安装包`（绝不静默覆盖安装，默认空闲态保持清爽）。
  - `native-ui/src/shell.rs`：应用内 Toast 固定至 `Anchor::BottomRight`；独立审查发现默认底边距压住 `30px` 高状态栏后，新增 `sync_notification_settings`（`margins.bottom = px(42.0)`、`margins.right = px(14.0)`），确保 Toast 悬浮于状态栏上方 `12px`。
- **全仓验证与独立 UI 复核**：
  - `native-ui`：`cargo +1.100.1 fmt --check`、`rustfmt +1.100.1 --edition 2024 --check src/shell.rs`、`clippy --release --locked --all-targets -- -D warnings` 全部零警告通过；`test --release --locked` **53 passed, 0 failed, 0 ignored**（含 `shell.rs` 修订后复跑通过）；`build --release --locked` 通过；静态残留扫描 **0** 匹配。
  - 全仓既有回归：`cargo test --workspace --locked` **201 passed, 0 failed, 3 ignored**；`node scripts/test_extension_transport.cjs` **PASS**；`node scripts/test_extension_ui.cjs`（Volta Playwright）**PASS**；`npm --prefix ui run test:store` **11 passed, 0 failed**。
  - 三套 Windows QA 脚本（`capture.py`、`qa_popups.py`、`qa_dynamic.py`）全部退出码 `0`：共 **26** 张新鲜 PNG，`demo.bin` / `popup-demo.bin` 逐字节一致，`AlertDialog` `Esc` 关闭（`diff=0.754`），`ctrl_n=0.053`，中文 `WM_CHAR` `"镜像"` 过滤（`zh=0.043`），SQLite `integrity_check == ok`，无 `AnythingGPUIpreview` 注册表残留，日志干净。
  - 独立只读审查员 `d4ee8518-255d-4f19-b4fa-00341ef668fa`（未读取源码）：首轮发现右下角 Toast 默认底边距压住状态栏；修复边距并补抓点击扩展页 `复制令牌` 的实证图 `26-toast-above-statusbar.png` 后，最终签收 **`PASS（7/7 通过，阻断项：0）`**（`26` 确认 Toast 完整悬浮在状态栏上方、无压线无遮挡；`05`/`07`/`08`/`09`/`16` 零回归）。
  - 诚实记录非阻塞轻微观察：`16` 窄框长路径水平裁切（可补悬浮 Tooltip）、设置页与弹窗页 `浏览...` 按钮图标风格统一、`08` 桌面集成开关流式列宽、`26` Toast 与底栏文案轻微重复。
- **更新后产物与校验和**（安装器仅编译校验，未执行）：
  - `E:\cargo-target\release\anything-native-preview.exe`（`46,329,856` bytes）：SHA256 `138D2887BDBE3488C6AC6E5A3730D55F6C85F03EAB56FBDCF25CE9DB164D2A10`
  - `.smoke/dist/Anything-GPUI-v0.9.0-preview.1-windows-x64.zip`（`17,029,561` bytes）：SHA256 `273EC0DAA0298683BEE82952FDEBF25B227308F05B4FD11181707E041C34C653`
  - `.smoke/dist/Anything-GPUI-v0.9.0-preview.1-windows-x64-setup.exe`（`11,168,573` bytes，NSIS LZMA 23.9%）：SHA256 `051CD2EF2E6F0A871E653E6ABE27EF1638C8AF0E36F934CCFB8E1BF716B46EA7`
  - `.smoke/dist/anything-downloader-extension.zip`（`178,391` bytes）：SHA256 `297B686FE0F1F6B10A77AF6FD983BE1CF5E207812D0F75587EEEBB45983D4801`
  - `.smoke/Anything-GPUI-full-windows-x64.zip`（`17,029,561` bytes）：SHA256 `273EC0DAA0298683BEE82952FDEBF25B227308F05B4FD11181707E041C34C653`
  - `.smoke/Anything-GPUI-full-screenshots.zip`（26 张 PNG，`2,000,131` bytes）：SHA256 `EA2FC3CFAFB860CB0BDF0D77973EA2DBCA64B424C44B377DF44B19D448C04DE4`

## 2026-12-31 · 三平台 GitHub Actions CI 首轮全绿验证（`#52989293996`）

仅推送 `feature/gpui-0.9` 触发 `.github/workflows/gpui-ci.yml`（未改动 `main`、未创建 PR/Tag/Release、未触碰 `crates/dl-*` / `src-tauri/*` / `native-ui/Cargo.toml` / `native-ui/Cargo.lock`）。

- **推送前与首轮 CI 修复**：
  - `46bb60a`：修正 `native-ui/src/desktop.rs` 非 Windows 分支的 `dead_code` 守卫（`reveal_target_path`、`xml_escape`、`desktop_exec_escape`、`macos_launch_agent_plist`、`linux_autostart_desktop`、`read_file_autostart`、`write_file_autostart`）；在 `.github/workflows/gpui-ci.yml` 补充 `libx11-dev libx11-xcb-dev` 依赖并在 Unix 便携包中同步打入 `anything-downloader-extension.zip`（排除 `fixtures/`）及 SHA256SUMS。
  - 首轮 CI（`#52987758691`）中 `ubuntu-22.04` 与 `macos-latest` 均顺利编译 `gpui-kit = "=1.2.0"` 与全部依赖，仅在 `src/desktop.rs:149–150` 触发 `clippy::default-constructed-unit-structs`；提交 `982d4dd` 为 Windows/非 Windows `TaskbarHandle` 与 `BalloonHandle` 统一新增 `pub fn new() -> Self`（零 `#[allow]` 抑制），本地 `fmt` / `clippy` / `53/53` 测试通过后重推。
- **三平台 CI 全绿结果（Run `#52989293996`）**：
  - 链接：<https://github.com/CavinHuang/any-downloader/actions/runs/52989293996>
  - 提交：`982d4dd81be29a5df8a18a7d3284b1e5cef24b6e`
  - 所有平台均通过 `Format check`、`Clippy (--release --locked --all-targets -- -D warnings)`、`Test (--release --locked)`、`Build release (--locked)`、打包与产物上传：
    - `windows-latest`（job `164067531326`，`11m29s`）：**53 passed, 0 failed, 0 ignored**（3.72s）；产物 `anything-gpui-windows-x64`（`17,166,575` bytes；内含 `Anything-GPUI-v0.9.0-preview.1-windows-x64.zip` `17,034,795` bytes，SHA256 `18CB85E43F38BFA10A50E5D2891945622D1D3D2193AFFBDEC12EA015FC2BBD05`；注：runner 无 `makensis.exe`，NSIS 安装包仅在本地 NSIS v3.13 环境编译校验，CI 跳过）。
    - `macos-latest`（arm64，job `164067531175`，`14m49s`）：**53 passed, 0 failed, 0 ignored**（2.73s）；产物 `anything-gpui-macos-arm64`（`15,844,778` bytes，`.tar.gz` 内含可执行文件、说明与扩展包）。
    - `ubuntu-22.04`（x64，job `164067530864`，`10m32s`）：**53 passed, 0 failed, 0 ignored**（2.96s）；产物 `anything-gpui-linux-x64`（`25,966,447` bytes，`.tar.gz` 内含可执行文件、说明与扩展包）。
- **仍待执行的正式切换门槛**：macOS arm64 与 Linux x64 实机 GUI 交互/文件对话框/LaunchAgent 与 XDG 自启动/系统通知/IME 验收；Windows 100%/150%/200% 多 DPI 与真实微软拼音 IME 候选窗人工复核；代码签名/公证与生产 `minisign` 发布链路（含可选是否在 Windows CI 安装 NSIS）；以及 `release-checklist.md` §5.5 中的延期项产品决策。

## 2027-01-01 · 全部纳入 5 项延期项与独立网速测试窗口

按用户指令将 `release-checklist.md` §5.5 全部延期项（关机/休眠电源动作、拖拽队列排序、独立完成浮窗、全文正文搜索）以及**独立网速测试窗口**全部纳入 `native-ui/`，并在 `.github/workflows/gpui-ci.yml` 增加 Windows CI 自动安装 NSIS 产出 `*-setup.exe`（`crates/dl-*`、`src-tauri/*`、`native-ui/Cargo.toml`、`native-ui/Cargo.lock`、`main` 均未改动，未执行安装器）。

- **新增与变更**：
  - **电源完成动作与 30 秒可取消倒计时**（`desktop.rs`、`popups.rs`、`prefs.rs`、`shell.rs`、`service.rs`）：新增跨平台 `PowerAction` / `power_command_spec` / `execute_power_action`（含 Windows `CREATE_NO_WINDOW` 与测试安全阀 `ANYTHING_GPUI_DRY_RUN_POWER`）；`DoneAction` 扩展至 `无操作` / `打开目录` / `自动关闭` / `休眠电脑` / `关闭电脑` 并持久化 `after_done`；仅在所有未完成任务结束后二次校验 `engine.list_tasks` 才启动 30 秒倒计时（新任务启动自动取消，主窗与进度弹窗均可立即取消）。
  - **独立完成浮窗**（`completed_popup.rs`，`540×292`，单层 `Root`）：由 `Service::drain_completed()` 自动唤起（设置 → 高级 → 桌面集成可开关 `gpui_popup_completed`），支持批量完成切换胶囊、`复制路径`、`定位文件`、`忽略此项`、`全部关闭`、`Esc` 与删除任务联动关闭；关窗不退出后台进程。
  - **GPUI 原生拖拽队列排序**（`ops.rs`、`list.rs`、`shell.rs`）：排队视图（`status == 2 && sort == 0`）展示 `GripVertical` 把手、`DragTaskBadge`、`on_drag` / `can_drop` / `drag_over` / `on_drop`（位于 `.context_menu(...)` 之前）及 `queue_order` 排序；**重要发现**：新集成测试检出 `crates/dl-engine/src/engine.rs:1274–1305` 的 `"up"` / `"down"` 分支在 `queue_order` 不相等时交换方向反转（空操作），在不改动 `crates/dl-*` 前提下，已在 `native-ui/src/ops.rs` 改用 `compute_reordered_ids` / `compute_reordered_dir` + 逆序 `engine.reorder_queue(id, "top")` 彻底绕开并验证落库顺序准确。
  - **全文正文搜索**（`shell.rs`、`list.rs`）：主搜索栏支持 120 ms 防抖异步调用 `engine.search_content`，命中文章任务展示紫色 `正文命中` 标签及统计文案。
  - **独立网速测试窗口**（`speed_popup.rs`、`net.rs`，`620×540`，单层 `Root`）：`网络诊断` 第 3 张卡片切换为 `打开测速窗口` 入口；独立窗口提供 `自动优选` / `Cloudflare` / `CacheFly` 节点分段标签、实时 `MB/s` + `Mbps` 主读数、平滑 `AreaChart` 带宽曲线与 6 项指标，`Esc` 或关窗自动取消正在进行的测速且不退出主程序。
  - **Windows CI NSIS**：`.github/workflows/gpui-ci.yml` 增加 `choco install nsis --no-progress -y` 并向 `scripts/package-gpui.ps1` 传入 `-RequireInstaller`。
- **本地验证与独立 UI 复核**：
  - `native-ui`：`cargo +1.100.1 fmt --check`、`rustfmt +1.100.1 --edition 2024 --check src/shell.rs`、`clippy --release --locked --all-targets -- -D warnings` 全部零警告通过；`test --release --locked` **60 passed, 0 failed, 0 ignored**（新增 `power_command_spec_returns_expected_platform_command`、`completed_queue_dedups_preserves_selection_and_dismisses`、`compute_reordered_handles_drag_and_directions`、`fmt_mbps_and_server_labels_are_accurate`、`drag_reorder_and_bottom_persist_queue_order`、`content_task_full_text_search_matches_body`、`power_action_guard_blocks_while_unfinished_tasks_remain`）；`build --release --locked` 通过；静态残留扫描 **0** 匹配；`git diff --check` 干净。
  - 既有工作区回归：`cargo test --workspace --locked` **201 passed, 0 failed, 3 ignored**；`node scripts/test_extension_transport.cjs` **PASS**；`npm --prefix ui run test:store` **11 passed, 0 failed**。
  - Windows GUI QA（`capture.py`、`qa_popups.py`、`qa_dynamic.py`）全部退出码 `0`：全套 **30** 张 PNG 新鲜归档，`demo.bin` / `popup-demo.bin` 逐字节校验一致，`SpeedTestPopup` `Esc` 关闭不退主进程、`CompletedPopup` 在主窗最小化下自动弹出且关闭不退主进程、全文搜索 `nebula-search-qa` 过滤命中（`diff=0.032`）、SQLite `integrity_check == ok`、无 `AnythingGPUIpreview` 注册表残留，所有日志干净。
  - 独立只读审查员 `5ab34e58-9a56-4410-ae86-204ec3987a6c`（未读取源码）：首轮 `04`/`08`/`18`/`28`/`31` 通过、`27` 轻微留白建议，检出 `30` 因脚本点击了 `quick_link` 未命中搜索框；收紧 `CompletedPopup` 至 `540×292`、对齐排队表头 `14px` 把手列并修正 `capture.py` 扫描列后复检 **`PASS（3/3 通过，阻断项 0）`**（合计 **7/7 无阻断**）。
- **更新后产物与校验和**（安装器仅编译校验，未执行）：
  - `E:\cargo-target\release\anything-native-preview.exe`（`46,867,968` bytes）：SHA256 `6EA51DEE4215C6750424F6D05ACA59318A5617E358CD2A7281C7ADC7885A1AD1`
  - `.smoke/dist/Anything-GPUI-v0.9.0-preview.1-windows-x64.zip`（`17,174,005` bytes）：SHA256 `6ABB9DD419BEBED4877B1EDEC08B4A96CD999DF813BDBC477169F84F4819E37E`
  - `.smoke/dist/Anything-GPUI-v0.9.0-preview.1-windows-x64-setup.exe`（`11,226,613` bytes，NSIS LZMA 23.7%）：SHA256 `613A1852DEF261C7260C63773E0A89020692078661D456E968057910A8981780`
  - `.smoke/dist/anything-downloader-extension.zip`（`178,391` bytes）：SHA256 `297B686FE0F1F6B10A77AF6FD983BE1CF5E207812D0F75587EEEBB45983D4801`
  - `.smoke/Anything-GPUI-full-windows-x64.zip`（`17,174,005` bytes）：SHA256 `6ABB9DD419BEBED4877B1EDEC08B4A96CD999DF813BDBC477169F84F4819E37E`
  - `.smoke/Anything-GPUI-full-screenshots.zip`（30 张 PNG，`2,223,187` bytes）：SHA256 `225223B87C9C0983F1B1147F0F1E86B84172F4519A5F4DBCD1ED480D7B4301E2`
- **三平台 CI 全绿结果（Run [`#53061157086`](https://github.com/CavinHuang/any-downloader/actions/runs/53061157086) · 提交 `bf735f1`）**：
  - `windows-latest`（job `164306231984`，`5m29s`）：**60 passed, 0 failed, 0 ignored**（3.39s）；已自动安装 NSIS 并产出上传 `anything-gpui-windows-x64`（`28,537,781` bytes，内含 `Anything-GPUI-v0.9.0-preview.1-windows-x64-setup.exe` `11,236,267` bytes SHA256 `567E781CB36793FF2FC7119DEBC489B475BAC4071433F9AE267ED1AB94A52706` 及 `Anything-GPUI-v0.9.0-preview.1-windows-x64.zip` `17,181,910` bytes SHA256 `D36EC5BF1338BCC5BC2460DCF1693383CD5AD8F36856DE6B4D17E2BF12363EB3`）。
  - `macos-latest`（arm64，job `164306231675`，`2m38s`）：**60 passed, 0 failed, 0 ignored**（2.51s）；产物 `anything-gpui-macos-arm64`（`15,978,584` bytes）。
  - `ubuntu-22.04`（x64，job `164306232273`，`2m27s`）：**60 passed, 0 failed, 0 ignored**（3.07s）；产物 `anything-gpui-linux-x64`（`26,110,809` bytes）。

## 2027-01-01 · v0.9.0 正式发布切换准备（identity / 打包 / 签名 / CI）

在 `feature/gpui-0.9` 上完成 `v0.9.0` 正式版切换准备（**尚未合入 `main`、未打标签、未发布线上 Release**，`crates/dl-*` 与 `src-tauri/*` 均未改动）：

- **正式身份与 `v0.8.3` 数据兼容**：`native-ui/Cargo.toml` 改为 `anything-downloader` `0.9.0`，同步更新 `app.rc`、窗口标题/版本角标/状态栏、自启标识（`Anything Downloader` / `com.anythingdownloader.app` / `anything-downloader.desktop`）及 macOS/Linux 包内扩展查找路径；数据目录切换为 `dl_engine::data_dir()`、`data.db`（与 `v0.8.3` 完全一致），并新增 `service::prepare_db_in` 在无 `data.db` 时自动无损复制旧预览库 `tasks.sqlite`；关于页补齐验签后“立即安装更新”按钮。
- **三平台正式打包与签名链路**：
  - `scripts/gpui-installer.nsi` 与 `scripts/package-gpui.ps1`：产出 `Anything.Downloader_0.9.0_x64-setup.exe`（支持 `/P` 与 `/S` 静默升级及 `-IncludeSidecars`）与便携包 `Anything.Downloader_0.9.0_windows-x64.zip`。
  - 新增 `scripts/package-gpui-macos.sh`（`.dmg` + `.app.tar.gz`）与 `scripts/package-gpui-linux.sh`（`.AppImage` + `.tar.gz`）。
  - 新增独立工具 `tools/release-signer`（读取 `TAURI_SIGNING_PRIVATE_KEY` 与 `src-tauri/tauri.conf.json` 公钥，签发带 `version:` 受保护注释的 `.sig` 与 `latest.json` 并自检）。
  - 更新 `.github/workflows/gpui-ci.yml`（全三平台打包 + `release-signer` 任务）与 `.github/workflows/release.yml`（GPUI 三平台正式发布流水线），并同步更新 `docs/RELEASE.md` 与 `native-ui/README.md`。
- **本地验证**：
  - `native-ui`：`fmt`、`rustfmt src/shell.rs`、`clippy --release --locked --all-targets -- -D warnings` 零警告通过；`test --release --locked` **63 passed, 0 failed, 0 ignored**；`anything-downloader.exe --version` 输出 `anything-downloader 0.9.0`。
  - `tools/release-signer`：`fmt --check`、`clippy --locked --all-targets -- -D warnings`、`test --locked` **2 passed, 0 failed**。
  - 工作区回归：`cargo test --workspace --locked` 通过；`test_brand_icons.py`、`test_extension_transport.cjs`、`npm --prefix ui run test:store`（11/11）全部通过。
  - Windows 打包：`.smoke/dist/Anything.Downloader_0.9.0_x64-setup.exe`（`11,233,635` bytes，SHA256 `5FCC0542751501309BE461FC73BC5EC9E20D2DA94900263B58512282B9517D96`）、`Anything.Downloader_0.9.0_windows-x64.zip`（`17,204,908` bytes，SHA256 `B2AADC478B1FAFA343178557BA61E2B7B5A1F0D7D0F409C69CBB7EFED7023018`）。
  - 隔离 GUI 冒烟确认标题/状态栏/关于页均为 `v0.9.0`，高级页已移除预览自启标签，全文搜索直接使用 `data.db` 命中 `正文命中`，4 份日志均正常 `shutdown ok`。
