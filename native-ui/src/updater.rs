use base64::{Engine as _, engine::general_purpose::STANDARD};
use minisign_verify::{PublicKey, Signature};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

const TAURI_CONF: &str = include_str!("../../src-tauri/tauri.conf.json");

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ManifestEntry {
    pub version: String,
    pub url: String,
    pub signature: String,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UpdateCheck {
    Available(ManifestEntry),
    UpToDate { latest: String },
    PreviewAhead { stable: String },
    Error(String),
}

pub(crate) fn current_platform_key() -> &'static str {
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "windows-x86_64"
    }
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "darwin-aarch64"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "darwin-x86_64"
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        "linux-x86_64"
    }
    #[cfg(not(any(
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "x86_64")
    )))]
    {
        "unknown"
    }
}

#[derive(Debug, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<String>,
}

fn parse_semver(raw: &str) -> Option<SemVer> {
    let trimmed = raw
        .trim()
        .trim_start_matches(['v', 'V'])
        .split('+')
        .next()?;
    let (core, pre_str) = match trimmed.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (trimmed, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let pre = match pre_str {
        Some(p) if !p.is_empty() => p.split('.').map(ToOwned::to_owned).collect(),
        _ => Vec::new(),
    };
    Some(SemVer {
        major,
        minor,
        patch,
        pre,
    })
}

fn cmp_semver(a: &SemVer, b: &SemVer) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a.major, a.minor, a.patch).cmp(&(b.major, b.minor, b.patch)) {
        Ordering::Equal => match (a.pre.is_empty(), b.pre.is_empty()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => {
                for (x, y) in a.pre.iter().zip(b.pre.iter()) {
                    let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
                        (Ok(nx), Ok(ny)) => nx.cmp(&ny),
                        (Ok(_), Err(_)) => Ordering::Less,
                        (Err(_), Ok(_)) => Ordering::Greater,
                        (Err(_), Err(_)) => x.cmp(y),
                    };
                    if ord != Ordering::Equal {
                        return ord;
                    }
                }
                a.pre.len().cmp(&b.pre.len())
            }
        },
        other => other,
    }
}

pub(crate) fn is_newer_version(remote: &str, current: &str) -> bool {
    match (parse_semver(remote), parse_semver(current)) {
        (Some(r), Some(c)) => cmp_semver(&r, &c) == std::cmp::Ordering::Greater,
        _ => false,
    }
}

fn decode_b64_utf8(value: &str) -> Result<String, String> {
    let bytes = STANDARD
        .decode(value.trim())
        .map_err(|e| format!("Base64 解码失败：{e}"))?;
    String::from_utf8(bytes).map_err(|e| format!("签名/公钥不是有效 UTF-8：{e}"))
}

pub(crate) fn embedded_pubkey() -> Result<String, String> {
    let conf: serde_json::Value =
        serde_json::from_str(TAURI_CONF).map_err(|e| format!("内置配置解析失败：{e}"))?;
    conf["plugins"]["updater"]["pubkey"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| "缺少内置更新公钥".into())
}

pub(crate) fn parse_manifest(raw: &[u8], platform: &str) -> Result<ManifestEntry, String> {
    let json: serde_json::Value =
        serde_json::from_slice(raw).map_err(|e| format!("更新清单 JSON 解析失败：{e}"))?;
    let version = json["version"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "更新清单缺少 version 字段".to_string())?
        .to_string();
    let entry = json["platforms"]
        .get(platform)
        .ok_or_else(|| format!("更新清单未包含平台 {platform}"))?;
    let url = entry["url"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "更新清单缺少下载地址".to_string())?
        .to_string();
    let signature = entry["signature"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "更新清单缺少签名".to_string())?
        .to_string();
    let notes = json["notes"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    Ok(ManifestEntry {
        version,
        url,
        signature,
        notes,
    })
}

pub(crate) fn validate_download_url(raw_url: &str, version: &str) -> Result<(), String> {
    let parsed = Url::parse(raw_url.trim()).map_err(|_| "更新地址格式无效".to_string())?;
    if parsed.scheme() != "https" || parsed.host_str() != Some("github.com") {
        return Err("更新地址必须来自 https://github.com".into());
    }
    if parsed.port().is_some() || !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("更新地址不得包含端口或凭证".into());
    }
    let clean_ver = version.trim().trim_start_matches('v');
    let expected_prefix = format!("/CavinHuang/any-downloader/releases/download/v{clean_ver}/");
    if !parsed.path().starts_with(&expected_prefix)
        || parsed
            .path_segments()
            .is_some_and(|mut segs| segs.any(|s| s == ".." || s == "."))
    {
        return Err("更新地址路径与声明版本或仓库不匹配".into());
    }
    Ok(())
}

pub(crate) fn verify_signature(
    bytes: &[u8],
    pubkey_b64: &str,
    signature_b64: &str,
    expected_version: Option<&str>,
) -> Result<Option<String>, String> {
    let key_text = decode_b64_utf8(pubkey_b64)?;
    let sig_text = decode_b64_utf8(signature_b64)?;
    let key = PublicKey::decode(&key_text).map_err(|e| format!("更新公钥无效：{e}"))?;
    let sig = Signature::decode(&sig_text).map_err(|e| format!("更新签名无效：{e}"))?;
    key.verify(bytes, &sig, true)
        .map_err(|e| format!("更新包签名校验失败：{e}"))?;
    let signed_version = sig
        .trusted_comment()
        .split('\t')
        .find_map(|entry| entry.strip_prefix("version:"))
        .map(ToOwned::to_owned);
    if let Some(expected) = expected_version
        && signed_version.as_deref() != Some(expected)
    {
        return Err(format!(
            "签名中的版本 ({}) 与声明版本 ({expected}) 不一致",
            signed_version.as_deref().unwrap_or("缺失")
        ));
    }
    Ok(signed_version)
}

#[cfg(test)]
pub(crate) async fn download_and_verify_staging(
    engine: &dl_engine::Engine,
    url: &str,
    pubkey_b64: &str,
    signature_b64: &str,
    expected_version: Option<&str>,
    staging_root: &Path,
) -> Result<PathBuf, String> {
    download_and_verify_staging_with_progress(
        engine,
        url,
        pubkey_b64,
        signature_b64,
        expected_version,
        staging_root,
        |_, _| {},
    )
    .await
}

pub(crate) async fn download_and_verify_staging_with_progress(
    engine: &dl_engine::Engine,
    url: &str,
    pubkey_b64: &str,
    signature_b64: &str,
    expected_version: Option<&str>,
    staging_root: &Path,
    on_progress: impl Fn(u64, Option<u64>) + Send + Sync + 'static,
) -> Result<PathBuf, String> {
    if !staging_root.is_absolute()
        || staging_root
            .components()
            .any(|c| matches!(c, Component::ParentDir))
    {
        return Err("更新暂存目录必须是合法绝对路径".into());
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let stage_dir = staging_root.join(format!("update-stage-{}-{stamp}", std::process::id()));
    tokio::fs::create_dir_all(&stage_dir)
        .await
        .map_err(|e| format!("创建更新暂存目录失败：{e}"))?;

    let downloaded = engine
        .download_artifact(url, &stage_dir, on_progress)
        .await
        .map_err(|e| {
            let _ = std::fs::remove_dir_all(&stage_dir);
            format!("下载更新包失败：{e}")
        })?;

    let pubkey_owned = pubkey_b64.to_string();
    let sig_owned = signature_b64.to_string();
    let ver_owned = expected_version.map(ToOwned::to_owned);
    let check_path = downloaded.clone();
    let verified = tokio::task::spawn_blocking(move || -> Result<(), String> {
        let data = std::fs::read(&check_path).map_err(|e| format!("读取更新包失败：{e}"))?;
        let _ = verify_signature(&data, &pubkey_owned, &sig_owned, ver_owned.as_deref())?;
        Ok(())
    })
    .await
    .map_err(|e| format!("验签线程异常：{e}"))
    .and_then(|r| r);

    if let Err(err) = verified {
        let _ = std::fs::remove_dir_all(&stage_dir);
        return Err(err);
    }
    Ok(downloaded)
}

pub(crate) async fn check_update(proxy: Option<&str>) -> UpdateCheck {
    let Ok(builder) = dl_net::apply_proxy(
        reqwest::Client::builder()
            .user_agent("any-downloader")
            .timeout(Duration::from_secs(10)),
        proxy,
    ) else {
        return UpdateCheck::Error("检查失败：代理配置无效".into());
    };
    let Ok(client) = builder.build() else {
        return UpdateCheck::Error("检查失败：无法初始化网络客户端".into());
    };

    let current = env!("CARGO_PKG_VERSION");
    let platform = current_platform_key();
    if let Ok(resp) = client
        .get("https://github.com/CavinHuang/any-downloader/releases/latest/download/latest.json")
        .send()
        .await
        && resp.status().is_success()
        && let Ok(bytes) = resp.bytes().await
        && let Ok(entry) = parse_manifest(&bytes, platform)
    {
        if let Err(err) = validate_download_url(&entry.url, &entry.version) {
            return UpdateCheck::Error(err);
        }
        return if is_newer_version(&entry.version, current) {
            UpdateCheck::Available(entry)
        } else if is_newer_version(current, &entry.version) {
            UpdateCheck::PreviewAhead {
                stable: entry.version,
            }
        } else {
            UpdateCheck::UpToDate {
                latest: entry.version,
            }
        };
    }

    let Ok(resp) = client
        .get("https://api.github.com/repos/CavinHuang/any-downloader/releases/latest")
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
    else {
        return UpdateCheck::Error("检查失败：无法连接 GitHub API".into());
    };
    if !resp.status().is_success() {
        return UpdateCheck::Error(format!(
            "检查失败：GitHub API 返回 HTTP {}",
            resp.status().as_u16()
        ));
    }
    let Ok(body) = resp.json::<serde_json::Value>().await else {
        return UpdateCheck::Error("检查失败：响应数据解析失败".into());
    };
    let draft = body
        .get("draft")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let pre = body
        .get("prerelease")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    match body
        .get("tag_name")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(tag) if !draft && !pre => {
            if is_newer_version(tag, current) {
                UpdateCheck::Error(format!("发现正式版 {tag}，但未获取到当前平台签名清单"))
            } else if is_newer_version(current, tag) {
                UpdateCheck::PreviewAhead {
                    stable: tag.trim_start_matches(['v', 'V']).to_string(),
                }
            } else {
                UpdateCheck::UpToDate {
                    latest: tag.trim_start_matches(['v', 'V']).to_string(),
                }
            }
        }
        _ => UpdateCheck::Error("未找到稳定版本发布信息".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::{embedded_pubkey, parse_manifest, validate_download_url, verify_signature};
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use minisign_verify::PublicKey;

    pub(super) const TEST_PUBKEY_TEXT: &str = "untrusted comment: minisign public key E7620F1842B4E81F\nRWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
    pub(super) const TEST_SIG_TEXT: &str = "untrusted comment: signature from minisign secret key\nRUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=\ntrusted comment: timestamp:1556193335\tfile:test\ny/rUw2y8/hOUYjZU71eHp/Wo1KZ40fGy2VJEDl34XMJM+TX48Ss/17u3IvIfbVR1FkZZSNCisQbuQY+bHwhEBg==";

    #[test]
    fn embedded_production_pubkey_decodes() {
        let b64 = embedded_pubkey().unwrap();
        let bytes = STANDARD.decode(b64.trim()).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        PublicKey::decode(&text).unwrap();
    }

    #[test]
    fn minisign_vector_verifies_and_rejects_corruption_and_wrong_key() {
        let pk_b64 = STANDARD.encode(TEST_PUBKEY_TEXT);
        let sig_b64 = STANDARD.encode(TEST_SIG_TEXT);
        assert!(verify_signature(b"test", &pk_b64, &sig_b64, None).is_ok());
        assert!(verify_signature(b"Test", &pk_b64, &sig_b64, None).is_err());
        assert!(verify_signature(b"test", &pk_b64, "AAAA", None).is_err());
        // Missing version comment must be rejected when expected_version is enforced
        assert!(verify_signature(b"test", &pk_b64, &sig_b64, Some("0.9.0")).is_err());
    }

    #[test]
    fn semver_comparison_handles_stable_and_preview_versions() {
        assert!(super::is_newer_version("0.9.0", "0.9.0-preview.1"));
        assert!(super::is_newer_version(
            "0.9.0-preview.10",
            "0.9.0-preview.2"
        ));
        assert!(super::is_newer_version("0.9.1", "v0.9.0"));
        assert!(super::is_newer_version("0.9.0-preview.1", "0.8.3"));
        assert!(!super::is_newer_version("0.8.3", "0.9.0-preview.1"));
        assert!(!super::is_newer_version("v0.9.0", "0.9.0"));
        assert!(!super::is_newer_version("invalid", "0.9.0"));
    }

    #[test]
    fn manifest_parse_and_url_allowlist() {
        let raw = serde_json::json!({
            "version": "0.9.0",
            "notes": "preview",
            "platforms": {
                "windows-x86_64": {
                    "url": "https://github.com/CavinHuang/any-downloader/releases/download/v0.9.0/setup.exe",
                    "signature": "SIG123"
                }
            }
        })
        .to_string();
        let entry = parse_manifest(raw.as_bytes(), "windows-x86_64").unwrap();
        assert_eq!(entry.version, "0.9.0");
        assert!(validate_download_url(&entry.url, &entry.version).is_ok());
        assert!(validate_download_url(&entry.url, "0.8.3").is_err());
        assert!(
            validate_download_url(
                "http://github.com/CavinHuang/any-downloader/releases/download/v0.9.0/a.exe",
                "0.9.0"
            )
            .is_err()
        );
        assert!(
            validate_download_url(
                "https://evil.example/CavinHuang/any-downloader/releases/download/v0.9.0/a.exe",
                "0.9.0"
            )
            .is_err()
        );
        assert!(
            validate_download_url(
                "https://github.com/CavinHuang/any-downloader/releases/download/v0.9.0/../other/a.exe",
                "0.9.0"
            )
            .is_err()
        );
    }
}
