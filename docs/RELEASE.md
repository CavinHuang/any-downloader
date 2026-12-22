# 发布与自动更新（GitHub Releases 分发）

桌面端通过 `tauri-plugin-updater` 检查版本和安装更新，通过 `dl-engine` 下载 GitHub Release 中的更新包。

更新下载沿用应用的代理、并发、限速和重试设置，共享主机并发记录与全局限速。任务记录保存在内存中，文件写入独立临时目录，不进入用户队列。支持同一次更新中的分段重试，退出应用后重新下载。

安装前使用内嵌公钥验证完整文件，并检查签名中受保护的 `version` 与清单版本一致。签名缺少版本或校验失败时停止安装。若变更仓库或分发域名，需同步调整 `src-tauri/src/app_update.rs` 中的来源检查。

## 分发链路

```
main 合并版本号变更（或推送 tag v*）→ GitHub Actions（.github/workflows/release.yml）
  → tauri build（三平台安装包、更新包和对应的 .sig 签名）
  → 创建 GitHub Release，上传安装包与 latest.json
  → 已安装客户端按 tauri.conf.json 的端点轮询：
    https://github.com/CavinHuang/any-downloader/releases/latest/download/latest.json
  → 版本更新 → 验签（内嵌公钥）→ 下载 → passive 静默安装 → 重启生效
```

客户端入口：

- 自动链路（设置 `update_auto` 可关，默认开）：启动 4 秒后静默首查，此后每 6 小时再查
  （应用常驻托盘，只查一次会漏掉运行期间发布的新版本）；发现新版本**自动后台下载安装**：
  右上角设置图标出现角标，悬停显示状态 tooltip（版本 / 进度 / 失败原因），
  完整进度与「立即重启」在设置 → 「05 / 关于与更新」，重启始终由用户点击生效。
  设置 → 「05 / 关于与更新」手动「检查更新」同处（同一状态机，`ui/src/updater.ts`）。

## 一次性配置（Repo Secrets）

更新包必须签名，客户端内嵌公钥验签（`tauri.conf.json → plugins.updater.pubkey`）。
签名密钥对已于 2026-10-17 生成（空密码）：

| 项 | 值 |
| --- | --- |
| 私钥文件 | `C:\Users\A\.tauri\any-downloader.key` |
| 私钥内容 | 配置到 GitHub Secrets：`TAURI_SIGNING_PRIVATE_KEY` |
| 私钥密码 | 空（`TAURI_SIGNING_PRIVATE_KEY_PASSWORD` 留空或设空串） |
| 公钥 | 已内嵌 `tauri.conf.json` |

```bash
# 查看私钥内容，复制到 GitHub → Settings → Secrets and variables → Actions
cat ~/.tauri/any-downloader.key
```

**务必备份私钥**（建议离线保存一份）。私钥丢失后无法签发后续更新，
已装用户将收不到任何自动更新，只能手动卸载重装；更换密钥同理。

## 发布步骤

1. 在 PR 中将 `src-tauri/tauri.conf.json` 的 `version` 更新到新版本（如 `0.4.1`）。
2. 确认 CI 通过后将 PR 合并到 `main`。工作流只在配置文件版本变更时自动发布，`tauri-action` 根据配置创建相应的 `v__VERSION__` tag 和 GitHub Release。
3. 也可手动推送与配置版本相同的 `v*` tag，沿用原有发布流程。**切勿用不匹配的版本 tag 发布。**
4. Release 页核对安装包及签名、`latest.json`，再核对客户端自动更新端点。工作流采用 `releaseDraft: false`，成功后直接发布。

根 `Cargo.toml` workspace 版本可能独立于桌面产品版本，并非 updater 的判定依据。

## 更新包产物

每次发布会产出：

- Windows：`Anything.Downloader_<ver>_x64-setup.exe`（安装包）+ updater 签名产物
- macOS arm64：`.dmg` / `.app`（未签名，首启需右键 → 打开）+ `.app.tar.gz` + `.sig`
- Linux x64：`.AppImage` + `.AppImage.sig`
- `latest.json` — 多平台版本清单（windows-x86_64 / darwin-aarch64 / linux-x86_64）
- `anything-downloader-extension.zip` — 浏览器扩展独立安装包（`extension-package` job
  直接 zip `extension/`，排除本地测试用 fixtures；资产名固定，landing 页经
  `releases/latest/download/` 直链引用，勿改名。用户教程见 [EXTENSION-INSTALL.md](EXTENSION-INSTALL.md)）
- 此外 `tauri.conf.json` 的 `bundle.resources` 会把仓库 `extension/` 目录随三平台
  安装包装进软件目录（`../extension` 直接映射，无暂存步骤；安装目录会包含
  惰性的本地测试 fixtures，独立 zip 仍排除）。应用内「安装浏览器扩展」弹窗
  据此指引，改扩展后无需单独配置。

三平台并行构建（release.yml 矩阵）。macOS 应用未签名——如需消除 Gatekeeper
提示，后续接入 Apple Developer ID 签名与公证（TAURI_APPLE 名下 Secrets）。

## 本地验证

```bash
# 一键打包（构建 dl-cli/dl-server + 抓取 yt-dlp/deno + NSIS 安装器；
# 需签名密钥在 TAURI_SIGNING_PRIVATE_KEY，或临时 export 后再跑）
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\bundle.ps1

# 仅验证 UI 与 Rust 编译
npm run build --prefix ui
cargo check -p dl-app
```

注意：`src-tauri/binaries/` 在 .gitignore 里，**不入库**。CI（release.yml）
按同样顺序自行准备 sidecar；本机 0 字节占位文件会被 fetch 脚本按
「<1MB 视为缺失」强制重新下载。

本地跑低版本 → 高版本升级链路：`npm run tauri build` 不够（需真实
Release），可直接推 `v0.0.0-test` 类预发布 tag 验证整条流水线后删除。
