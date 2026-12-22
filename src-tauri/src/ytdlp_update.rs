//! yt-dlp 自动更新：媒体站点改版频繁，过期的 yt-dlp 是适配失效的第一原因。
//! 启动后延迟首查 + 每 24h 轮询；版本探测走 releases/latest/download 的
//! 302 Location（GitHub API 匿名限额极易 403，绕开），发现新版下载到
//! 数据目录托管副本（`managed/`，可写、跨应用版本存活，解析链优先于
//! 安装器内置副本），校验版本后原子落盘（Windows 读取 PE 版本并核对发布摘要）。
//! 开关：设置 `ytdlp_auto_update`（缺省开）。代理沿用设置 `proxy`。

use std::time::Duration;

use dl_engine::Engine;
use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

pub fn spawn(handle: AppHandle, engine: Engine) {
    tauri::async_runtime::spawn(async move {
        // 延迟首查：避开启动瞬间的磁盘/网络争用
        tokio::time::sleep(Duration::from_secs(45)).await;
        loop {
            if let Err(e) = tick(&handle, &engine).await {
                tracing::warn!(error = %e, "yt-dlp auto-update tick failed");
            }
            tokio::time::sleep(Duration::from_secs(24 * 3600)).await;
        }
    });
}

async fn tick(handle: &AppHandle, engine: &Engine) -> Result<(), String> {
    let off = engine
        .get_setting("ytdlp_auto_update")
        .await
        .map_err(|e| e.to_string())?
        .is_some_and(|v| v == "off");
    if off {
        return Ok(());
    }
    let proxy = engine.effective_proxy().await.map_err(|e| e.to_string())?;

    let local = local_version(engine).await;
    let Some((tag, url)) = fetch_latest(proxy.as_deref()).await? else {
        return Err("release payload missing asset".into());
    };
    if local.as_deref() == Some(tag.as_str()) {
        tracing::debug!(%tag, "yt-dlp up to date");
        return Ok(());
    }
    // 日期格式 tag（YYYY.MM.DD[.N]）：仅向新走，避免源回滚时本地反被降级
    if let (Some(l), Some(r)) = (parse_date(&tag), local.as_deref().and_then(parse_date)) {
        if r >= l {
            return Ok(());
        }
    }
    tracing::info!(%tag, ?local, "updating yt-dlp");
    download_verified(engine, &tag, &url).await?;
    tracing::info!(%tag, "yt-dlp updated");
    let _ = handle
        .notification()
        .builder()
        .title("yt-dlp 已自动更新")
        .body(format!("站点适配内核升级至 {tag}，媒体下载能力保持最新。"))
        .show();
    Ok(())
}

// ---- 版本探测：与 ytdlp_task 的解析链保持同序（设置 > 托管 > 内置 > PATH）----

async fn local_version(engine: &Engine) -> Option<String> {
    let setting = engine.get_setting("yt_dlp_path").await.ok().flatten();
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|x| x.to_path_buf()));
    let managed = dl_engine::managed_bin_dir().join(dl_engine::managed_ytdlp_name());
    let bundled = exe_dir.as_ref().map(|d| {
        d.join(if cfg!(windows) {
            "yt-dlp.exe"
        } else {
            "yt-dlp"
        })
    });
    let candidates: Vec<String> = [
        setting.filter(|s| !s.trim().is_empty()),
        managed.exists().then(|| managed.display().to_string()),
        bundled
            .filter(|p| p.exists())
            .map(|p| p.display().to_string()),
        Some("yt-dlp".to_string()),
    ]
    .into_iter()
    .flatten()
    .collect();
    for exe in candidates {
        if let Some(v) = file_version(&exe).await {
            return Some(v);
        }
    }
    None
}

// Reading the PE resource avoids running the PyInstaller bootloader or its
// children during unattended checks, even when the app is hidden in the tray.
#[cfg(windows)]
async fn file_version(exe: &str) -> Option<String> {
    let path = std::path::PathBuf::from(exe);
    tokio::task::spawn_blocking(move || {
        if path.components().count() == 1 {
            let name = if path.extension().is_none() {
                path.with_extension("exe")
            } else {
                path
            };
            return std::env::split_paths(&std::env::var_os("PATH")?)
                .find_map(|dir| pe_version(&dir.join(&name)));
        }
        pe_version(&path)
    })
    .await
    .ok()?
}

#[cfg(windows)]
fn pe_version(path: &std::path::Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW, VS_FIXEDFILEINFO,
    };
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: the path and root query are NUL-terminated. The returned
    // resource pointer is valid within the version buffer until it is dropped.
    let info = unsafe {
        let size = GetFileVersionInfoSizeW(path.as_ptr(), std::ptr::null_mut());
        if size == 0 || size > 4 * 1024 * 1024 {
            return None;
        }
        let mut bytes = vec![0u8; size as usize];
        if GetFileVersionInfoW(path.as_ptr(), 0, size, bytes.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let mut root = std::ptr::null_mut();
        let mut len = 0;
        if VerQueryValueW(
            bytes.as_ptr().cast(),
            [92u16, 0].as_ptr(),
            &mut root,
            &mut len,
        ) == 0
            || root.is_null()
            || (len as usize) < std::mem::size_of::<VS_FIXEDFILEINFO>()
        {
            return None;
        }
        root.cast::<VS_FIXEDFILEINFO>().read_unaligned()
    };
    if info.dwSignature != 0xFEEF04BD {
        return None;
    }
    let (ms, ls) = (info.dwFileVersionMS, info.dwFileVersionLS);
    let mut version = format!("{}.{:02}.{:02}", ms >> 16, ms & 65535, ls >> 16);
    if ls & 65535 != 0 {
        version.push_str(&format!(".{}", ls & 65535));
    }
    Some(version)
}

#[cfg(not(windows))]
async fn file_version(exe: &str) -> Option<String> {
    let mut cmd = tokio::process::Command::new(exe);
    let out = cmd.arg("--version").output().await.ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

// ---- 最新版本探测：不走 GitHub API（匿名 60 次/时/IP 极易限流），改用
// releases/latest/download 的 302 Location 头解析 tag，全程零限额 ----

const LATEST_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download";

async fn fetch_latest(proxy: Option<&str>) -> Result<Option<(String, String)>, String> {
    let tag = latest_tag(proxy).await?;
    let Some(tag) = tag else {
        return Ok(None);
    };
    let url = format!("{LATEST_URL}/{}", platform_asset());
    // 版本化 URL 等价于 latest 资产；tag 已知，直接构造
    let url = url.replace("/latest/download/", &format!("/download/{tag}/"));
    Ok(Some((tag, url)))
}

/// 从 `releases/latest/download/<asset>` 的 302 Location 提取最新 tag。
async fn latest_tag(proxy: Option<&str>) -> Result<Option<String>, String> {
    let build = reqwest::Client::builder()
        .user_agent(concat!("AnythingDownloader/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(20));
    let build = dl_net::apply_proxy(build, proxy).map_err(|e| e.to_string())?;
    let client = build.build().map_err(|e| e.to_string())?;
    let resp = client
        .get(format!("{LATEST_URL}/{}", platform_asset()))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    // 302 → Location: .../releases/download/<tag>/<asset>
    let loc = resp
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| format!("expected redirect, got status {}", resp.status()))?;
    let tag = loc
        .split("/download/")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .map(str::to_string);
    Ok(tag)
}

fn platform_asset() -> &'static str {
    if cfg!(target_os = "windows") {
        "yt-dlp.exe"
    } else if cfg!(target_os = "macos") {
        "yt-dlp_macos"
    } else if cfg!(target_arch = "aarch64") {
        "yt-dlp_linux_aarch64"
    } else {
        "yt-dlp_linux"
    }
}

async fn download_verified(
    engine: &Engine,
    tag: &str,
    url: &str,
) -> Result<std::path::PathBuf, String> {
    let proxy = engine.effective_proxy().await.map_err(|e| e.to_string())?;
    let client = dl_net::client::build_client(proxy.as_deref()).map_err(|e| e.to_string())?;
    let dir = dl_engine::managed_bin_dir();
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| e.to_string())?;
    let name = dl_engine::managed_ytdlp_name();
    let part = dir.join(format!("{name}.part"));
    let final_path = dir.join(name);

    let mut resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    let mut file = tokio::io::BufWriter::new(
        tokio::fs::File::create(&part)
            .await
            .map_err(|e| e.to_string())?,
    );
    use tokio::io::AsyncWriteExt;
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
    }
    file.flush().await.map_err(|e| e.to_string())?;
    drop(file);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }

    // Windows never executes a staging file. Check the published digest as
    // well as its embedded version before replacing the managed binary.
    #[cfg(windows)]
    if let Err(err) = verify_digest(&client, url, &part).await {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(err);
    }
    let got = file_version(part.to_str().ok_or("non-utf8 path")?).await;
    if got.as_deref() != Some(tag) {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(format!("version mismatch: got {got:?}, want {tag}"));
    }
    tokio::fs::rename(&part, &final_path)
        .await
        .map_err(|e| e.to_string())?;
    Ok(final_path)
}

/// "2026.08.19" / "2026.08.19.2" → (2026, 8, 19)
fn parse_date(tag: &str) -> Option<(u32, u32, u32)> {
    let mut it = tag.trim().split('.');
    let y: u32 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    Some((y, m, d))
}

#[cfg(windows)]
async fn verify_digest(
    client: &reqwest::Client,
    url: &str,
    path: &std::path::Path,
) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    use tokio::io::AsyncReadExt;
    let base = url.rsplit_once('/').ok_or("invalid asset URL")?.0;
    let hashes = client
        .get(format!("{base}/SHA2-256SUMS"))
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;
    let expected = hashes
        .lines()
        .find_map(|line| {
            let mut fields = line.split_whitespace();
            let hash = fields.next()?;
            (fields.next()?.trim_start_matches('*') == platform_asset()).then_some(hash)
        })
        .ok_or("missing yt-dlp checksum")?;
    let mut f = tokio::fs::File::open(path)
        .await
        .map_err(|e| e.to_string())?;
    let mut buf = vec![0; 65536];
    let mut digest = Sha256::new();
    loop {
        let n = f.read(&mut buf).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        digest.update(&buf[..n]);
    }
    if !expected.eq_ignore_ascii_case(&format!("{:x}", digest.finalize())) {
        return Err("yt-dlp checksum mismatch".into());
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    #[tokio::test]
    #[ignore = "requires a local Windows yt-dlp release and its version"]
    async fn checks_staged_version_without_running_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("yt-dlp.exe.part");
        std::fs::copy(std::env::var_os("AD_YTDLP_EXE").unwrap(), &path).unwrap();
        let expected = std::env::var("AD_YTDLP_VERSION").unwrap();
        assert_eq!(
            file_version(path.to_str().unwrap()).await.as_deref(),
            Some(expected.as_str())
        );
    }

    #[tokio::test]
    async fn reads_version_without_launching() {
        let exe = std::env::current_exe().unwrap();
        let version = file_version(exe.to_str().unwrap()).await.unwrap();
        assert!(!version.is_empty());
        let dir = tempfile::tempdir().unwrap();
        let invalid = dir.path().join("yt-dlp.exe");
        std::fs::write(&invalid, b"invalid").unwrap();
        assert!(pe_version(&invalid).is_none());
    }
}
