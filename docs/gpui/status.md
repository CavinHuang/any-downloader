# GPUI 迁移记录

基线 3cb69fa。所有阶段以 README 中的门槛为准。

|批次|开发|代码验收|UI 验收|
|---|---|---|---|
|D00|[清单](inventory.md) 134d6c6|C00 清单覆盖通过|不适用，只有清单|
|D01|Windows 候选已构建|编译与启动通过|U01 初检通过，跨 DPI、输入法待测|
|D02|虚拟列表与筛选已交付，持续开发|未做原生性能对比|U02 滚动和搜索初检通过|
|D03–05|等待性能决策|待 C03–05|待 U03–05|
|D06–07|等待下载闭环|待 C06–07|待 U06–07|
|D08–09|等待系统集成|待 C08–09|待 U08–09|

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
