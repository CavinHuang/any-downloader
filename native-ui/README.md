# Anything Downloader · GPUI 下载引擎预览

Windows x64 解压后直接运行 anything-native-preview.exe。默认模式联网下载并保存真实文件。正式版可以继续保留，两个版本不共享任务库。请避免同时向同一目录下载同名文件。

## 快速体验

1. 按 Ctrl+N 新建，粘贴 HTTP 或 HTTPS 直链。多个链接用空格分隔。确认保存目录，进入确认页，再点「确认添加」。
2. 任务默认交由引擎队列调度。想稍后再开始，可在高级选项中选择保存为暂停。点击任务名称查看详情，宽窗口显示实时速度。支持暂停、恢复、取消、失败重试和批量操作。
3. 关闭窗口会请求暂停活动任务。下次启动后可手动恢复，排队任务可自动启动。续传取决于下载源的范围请求支持和文件是否变化。
4. 默认任务库在 %LOCALAPPDATA%\Anything-GPUI-Preview\tasks.sqlite，默认文件保存在同目录下的 Downloads。任务记录含原始链接，请妥善保管。测试可将 ANYTHING_GPUI_ROOT 设为独立的绝对目录。启动日志在临时目录的 anything-downloader-d01-* 子目录。

## 预览边界

- 代理、限速、并发等设置页选项尚未接入引擎，使用引擎默认策略。保存目录输入在本次会话生效，任务会保留各自的目录。诊断、嗅探、扩展和更新仍为演示。
- 本轮验证 Windows 本地 HTTP 下载。媒体合并、系统集成和正式升级通道仍需单独验收。此包不会替换正式版。
- 加 --demo 或 --count 进入纯内存演示模式。该模式提供示例链接、模拟推进和固定种子数据，不会发起下载。

## 从源码构建

在 native-ui 目录使用 Rust 1.100.1 和 Windows MSVC 工具链。独立 Cargo.lock 只用于该目录。

```powershell
cargo +1.100.1 fmt --check
rustfmt +1.100.1 --edition 2024 --check src/shell.rs
cargo +1.100.1 clippy --release --locked --all-targets -- -D warnings
cargo +1.100.1 test --release --locked
cargo +1.100.1 build --release --locked
cargo +1.100.1 run --release --locked -- --count 10000 --active 32 --seed 42 --dark
```
