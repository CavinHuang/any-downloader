# 发布与自动更新（GPUI 正式版 · GitHub Releases 分发）

自 `v0.9.0` 起，桌面端由纯原生 Rust **GPUI (`gpui-kit`)** 客户端（`native-ui/`）接管正式发布；数据目录与数据库文件名（`data.db`）继续沿用 `v0.8.x`，无需手动搬迁任务，启动时若存在旧预览库 `tasks.sqlite` 且无 `data.db` 也会自动无损复制迁移。

## 分发链路

```text
main 合并版本号变更（或推送匹配的 tag v*）→ GitHub Actions（.github/workflows/release.yml）
  → prepare：读取 native-ui/Cargo.toml version 并校验 tag 与版本一致
  → build：三平台并行构建、测试、抓取 yt-dlp/deno 并打包
      - Windows x64：Anything.Downloader_<ver>_x64-setup.exe + windows-x64.zip
      - macOS arm64：Anything.Downloader_<ver>_aarch64.dmg + Anything.Downloader_aarch64.app.tar.gz
      - Linux x64：Anything.Downloader_<ver>_amd64.AppImage + linux-x64.tar.gz
  → publish：打包 anything-downloader-extension.zip → 运行 tools/release-signer 使用
    TAURI_SIGNING_PRIVATE_KEY 生成 .sig 与 latest.json 并用内嵌公钥自检
    → 生成 SHA256SUMS.txt → 发布 GitHub Release
```

## 签名与密钥（沿用既有密钥对）

公钥仍以 `src-tauri/tauri.conf.json` 的 `plugins.updater.pubkey` 为唯一真源，`native-ui/src/updater.rs` 与 `tools/release-signer` 共同读取同一公钥：

- GitHub Secrets：`TAURI_SIGNING_PRIVATE_KEY`（支持原始 minisign 文本或 Base64）与 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`（无密码可留空）。
- 每个更新产物在签名时都写入受保护注释 `timestamp:<ts>\tfile:<filename>\tversion:<version>`，并在发布前调用 `minisign-verify` 自检；任一校验失败直接中断发布。
- **兼容性**：Windows NSIS 安装器支持 `/P` 与 `/S` 静默参数，确保已安装的 `v0.8.x` 客户端通过 `latest.json` 自动更新时无需人工选择语言弹窗即可平滑升级并重启至 `v0.9.0`。

## 正式发版步骤

1. 在 PR 中更新 `native-ui/Cargo.toml`（以及 `native-ui/app.rc`、`native-ui/Cargo.lock`）的版本号，如 `0.9.0`。
2. 确保 `GPUI CI`（Windows / macOS / Linux / `release-signer`）与 `CI` 全绿。
3. 合并到 `main`（或推送与版本号一致的 `v<ver>` 标签）。
4. 发布完成后在 Release 页核对全部安装包、`.sig`、`latest.json`、`anything-downloader-extension.zip` 与 `SHA256SUMS.txt`。

> 若发布预发布版本，使用含 `-` 的版本（如 `0.9.1-rc.1`）或在手动 `workflow_dispatch` 时勾选 `prerelease`；`prerelease` 不会覆盖 `releases/latest`。

## 本地验证

```powershell
# 打包 Windows 便携包与 NSIS 安装器（可选 -IncludeSidecars、-SkipBuild、-RequireInstaller）
pwsh -NoProfile -File scripts/package-gpui.ps1 -OutDir .smoke/dist -SkipBuild -RequireInstaller

# 校验签名工具
cd tools/release-signer
cargo +1.100.1 fmt --check
cargo +1.100.1 clippy --locked --all-targets -- -D warnings
cargo +1.100.1 test --locked
```

macOS / Linux 打包脚本分别为 `scripts/package-gpui-macos.sh` 与 `scripts/package-gpui-linux.sh`（支持 `--include-sidecars`）。
