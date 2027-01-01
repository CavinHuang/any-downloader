use base64::{engine::general_purpose::STANDARD, Engine as _};
use minisign::{SecretKey, SecretKeyBox};
use minisign_verify::{PublicKey as VerifyPublicKey, Signature as VerifySignature};
use serde_json::{json, Map, Value};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const DEFAULT_REPO: &str = "CavinHuang/any-downloader";

struct Config {
    version: String,
    repo: String,
    pubkey_from: PathBuf,
    notes: String,
    artifacts: Vec<(Vec<String>, PathBuf)>,
    out_dir: PathBuf,
}

fn parse_args() -> Result<Config, String> {
    let mut version: Option<String> = None;
    let mut repo = DEFAULT_REPO.to_string();
    let mut pubkey_from: Option<PathBuf> = None;
    let mut notes = String::new();
    let mut artifacts: Vec<(Vec<String>, PathBuf)> = Vec::new();
    let mut out_dir: Option<PathBuf> = None;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut next_val = |flag: &str| -> Result<String, String> {
            args.next()
                .ok_or_else(|| format!("missing value for {flag}"))
        };
        match arg.as_str() {
            "--version" => version = Some(next_val("--version")?),
            "--repo" => repo = next_val("--repo")?,
            "--pubkey-from" => pubkey_from = Some(PathBuf::from(next_val("--pubkey-from")?)),
            "--notes" => notes = next_val("--notes")?,
            "--out-dir" => out_dir = Some(PathBuf::from(next_val("--out-dir")?)),
            "--artifact" => {
                let raw = next_val("--artifact")?;
                let (plats, path) = raw.split_once('=').ok_or_else(|| {
                    format!("invalid --artifact value (expected plat1,plat2=path): {raw}")
                })?;
                let plat_list: Vec<String> = plats
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .collect();
                if plat_list.is_empty() || path.trim().is_empty() {
                    return Err(format!("invalid --artifact entry: {raw}"));
                }
                artifacts.push((plat_list, PathBuf::from(path.trim())));
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    let version = version
        .map(|v| v.trim().trim_start_matches(['v', 'V']).to_string())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| "--version is required".to_string())?;
    let pubkey_from = pubkey_from.ok_or_else(|| "--pubkey-from is required".to_string())?;
    let out_dir = out_dir.ok_or_else(|| "--out-dir is required".to_string())?;
    if artifacts.is_empty() {
        return Err("at least one --artifact is required".to_string());
    }
    Ok(Config {
        version,
        repo,
        pubkey_from,
        notes,
        artifacts,
        out_dir,
    })
}

fn decode_maybe_base64(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("empty key or signature".to_string());
    }
    if trimmed.starts_with("untrusted comment:") {
        return Ok(trimmed.to_string());
    }
    let compact: String = trimmed
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    let bytes = STANDARD
        .decode(&compact)
        .map_err(|e| format!("failed to base64-decode key/signature: {e}"))?;
    String::from_utf8(bytes).map_err(|e| format!("decoded key/signature is not UTF-8: {e}"))
}

fn load_pubkey_b64(conf_path: &Path) -> Result<String, String> {
    let raw = fs::read_to_string(conf_path)
        .map_err(|e| format!("failed to read {}: {e}", conf_path.display()))?;
    let json: Value = serde_json::from_str(&raw)
        .map_err(|e| format!("failed to parse {}: {e}", conf_path.display()))?;
    json["plugins"]["updater"]["pubkey"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .ok_or_else(|| format!("missing plugins.updater.pubkey in {}", conf_path.display()))
}

fn decode_secret_key(raw_key: &str, password: Option<&str>) -> Result<SecretKey, String> {
    let key_text = decode_maybe_base64(raw_key)?;
    let sk_box = SecretKeyBox::from_string(&key_text)
        .map_err(|e| format!("failed to parse minisign secret key: {e}"))?;
    // Always pass `Some(...)` so `minisign` never falls back to interactive stdin prompting in CI.
    let pw = password.unwrap_or("").to_string();
    sk_box
        .into_secret_key(Some(pw))
        .map_err(|e| format!("failed to decrypt minisign secret key: {e}"))
}

fn format_utc_iso8601(unix_secs: u64) -> String {
    let secs_of_day = unix_secs % 86_400;
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;

    // Howard Hinnant's civil_from_days algorithm (UTC proleptic Gregorian calendar).
    let z = (unix_secs / 86_400) as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn sign_and_verify_bytes(
    bytes: &[u8],
    filename: &str,
    version: &str,
    unix_secs: u64,
    sk: &SecretKey,
    pubkey_b64: &str,
) -> Result<String, String> {
    let trusted_comment = format!("timestamp:{unix_secs}\tfile:{filename}\tversion:{version}");
    let sig_box = minisign::sign(
        None,
        sk,
        Cursor::new(bytes),
        Some(trusted_comment.as_str()),
        Some("signature from tauri secret key"),
    )
    .map_err(|e| format!("minisign signing failed for {filename}: {e}"))?;
    let sig_text = sig_box.into_string();
    let sig_b64 = STANDARD.encode(sig_text.as_bytes());
    verify_signature_b64(bytes, pubkey_b64, &sig_b64, version)?;
    Ok(sig_b64)
}

fn verify_signature_b64(
    bytes: &[u8],
    pubkey_b64: &str,
    sig_b64: &str,
    expected_version: &str,
) -> Result<(), String> {
    let pk_text = decode_maybe_base64(pubkey_b64)?;
    let sig_text = decode_maybe_base64(sig_b64)?;
    let pk = VerifyPublicKey::decode(&pk_text)
        .map_err(|e| format!("invalid verification public key: {e}"))?;
    let sig = VerifySignature::decode(&sig_text)
        .map_err(|e| format!("invalid generated signature: {e}"))?;
    pk.verify(bytes, &sig, true)
        .map_err(|e| format!("self-verification failed: {e}"))?;
    let signed_ver = sig
        .trusted_comment()
        .split('\t')
        .find_map(|entry| entry.strip_prefix("version:"));
    if signed_ver != Some(expected_version) {
        return Err(format!(
            "signed version ({}) does not match expected ({expected_version})",
            signed_ver.unwrap_or("missing")
        ));
    }
    Ok(())
}

fn build_latest_json(
    version: &str,
    notes: &str,
    pub_date: &str,
    platforms: Map<String, Value>,
) -> Value {
    json!({
        "version": version,
        "notes": notes,
        "pub_date": pub_date,
        "platforms": platforms,
    })
}

fn run(cfg: Config) -> Result<(), String> {
    let raw_key = std::env::var("TAURI_SIGNING_PRIVATE_KEY")
        .map_err(|_| "TAURI_SIGNING_PRIVATE_KEY env var is required".to_string())?;
    let password = std::env::var("TAURI_SIGNING_PRIVATE_KEY_PASSWORD").ok();
    let sk = decode_secret_key(&raw_key, password.as_deref())?;
    let pubkey_b64 = load_pubkey_b64(&cfg.pubkey_from)?;

    let unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| format!("clock error: {e}"))?
        .as_secs();
    let pub_date = format_utc_iso8601(unix_secs);

    fs::create_dir_all(&cfg.out_dir)
        .map_err(|e| format!("failed to create {}: {e}", cfg.out_dir.display()))?;

    let mut platforms = Map::new();
    for (plat_keys, artifact_path) in &cfg.artifacts {
        if !artifact_path.is_file() {
            return Err(format!("artifact not found: {}", artifact_path.display()));
        }
        let filename = artifact_path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("invalid artifact filename: {}", artifact_path.display()))?;
        let bytes = fs::read(artifact_path)
            .map_err(|e| format!("failed to read {}: {e}", artifact_path.display()))?;
        let sig_b64 =
            sign_and_verify_bytes(&bytes, filename, &cfg.version, unix_secs, &sk, &pubkey_b64)?;
        let sig_path = artifact_path.with_file_name(format!("{filename}.sig"));
        fs::write(&sig_path, &sig_b64)
            .map_err(|e| format!("failed to write {}: {e}", sig_path.display()))?;

        let url = format!(
            "https://github.com/{}/releases/download/v{}/{filename}",
            cfg.repo, cfg.version
        );
        for key in plat_keys {
            platforms.insert(
                key.clone(),
                json!({
                    "signature": sig_b64,
                    "url": url,
                }),
            );
        }
        println!("signed & verified {filename} -> {}", sig_path.display());
    }

    let manifest = build_latest_json(&cfg.version, &cfg.notes, &pub_date, platforms);
    let manifest_bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|e| format!("failed to serialize latest.json: {e}"))?;
    let manifest_path = cfg.out_dir.join("latest.json");
    fs::write(&manifest_path, manifest_bytes)
        .map_err(|e| format!("failed to write {}: {e}", manifest_path.display()))?;
    println!("wrote {}", manifest_path.display());
    Ok(())
}

fn main() {
    let cfg = match parse_args() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
    };
    if let Err(e) = run(cfg) {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use minisign::{KeyAlgorithm, KeyPair};

    // Test vector from tauri-cli encrypted with an empty string password.
    const EMPTY_PW_ENCRYPTED_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHJzaWduIGVuY3J5cHRlZCBzZWNyZXQga2V5ClJXUlRZMEl5dkpDN09RZm5GeVAzc2RuYlNzWVVJelJRQnNIV2JUcGVXZUplWXZXYXpqUUFBQkFBQUFBQUFBQUFBQUlBQUFBQTZrN2RnWGh5dURxSzZiL1ZQSDdNcktiaHRxczQwMXdQelRHbjRNcGVlY1BLMTBxR2dpa3I3dDE1UTVDRDE4MXR4WlQwa1BQaXdxKy9UU2J2QmVSNXhOQWFDeG1GSVllbUNpTGJQRkhhTnROR3I5RmdUZi90OGtvaGhJS1ZTcjdZU0NyYzhQWlQ5cGM9Cg==";

    fn make_pair(password: Option<String>) -> (String, String) {
        let kp = match password {
            Some(pw) if !pw.is_empty() => {
                KeyPair::generate_encrypted_keypair(KeyAlgorithm::Ed25519, Some(pw)).unwrap()
            }
            _ => KeyPair::generate_encrypted_keypair(KeyAlgorithm::Ed25519, Some(String::new()))
                .unwrap(),
        };
        let sk_text = kp.sk.to_box(None).unwrap().into_string();
        let pk_text = kp.pk.to_box().unwrap().into_string();
        (STANDARD.encode(sk_text), STANDARD.encode(pk_text))
    }

    #[test]
    fn decrypts_empty_password_scrypt_encrypted_tauri_key() {
        for pw in [None, Some("")] {
            let sk = decode_secret_key(EMPTY_PW_ENCRYPTED_KEY, pw).unwrap();
            let sig_box = minisign::sign(
                None,
                &sk,
                Cursor::new(b"TAURI"),
                Some("timestamp:1\tfile:test\tversion:0.9.0"),
                Some("signature from tauri secret key"),
            )
            .unwrap();
            assert!(!sig_box.into_string().is_empty());
        }
        assert!(decode_secret_key(EMPTY_PW_ENCRYPTED_KEY, Some("wrong")).is_err());
    }

    #[test]
    fn sign_and_verify_empty_and_nonempty_password_keys() {
        for pw in [None, Some(String::new()), Some("hunter2".to_string())] {
            let (sk_b64, pk_b64) = make_pair(pw.clone());
            let sk = decode_secret_key(&sk_b64, pw.as_deref()).unwrap();
            let payload = b"anything-downloader-v0.9.0-artifact";
            let sig_b64 = sign_and_verify_bytes(
                payload,
                "Anything.Downloader_0.9.0_x64-setup.exe",
                "0.9.0",
                1_798_765_432,
                &sk,
                &pk_b64,
            )
            .unwrap();
            assert!(verify_signature_b64(payload, &pk_b64, &sig_b64, "0.9.0").is_ok());
            assert!(verify_signature_b64(payload, &pk_b64, &sig_b64, "0.8.3").is_err());
            let mut tampered = payload.to_vec();
            tampered[0] ^= 1;
            assert!(verify_signature_b64(&tampered, &pk_b64, &sig_b64, "0.9.0").is_err());
        }
    }

    #[test]
    fn utc_timestamp_and_latest_json_match_contract() {
        assert_eq!(format_utc_iso8601(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc_iso8601(1_798_430_485), "2026-12-28T04:01:25Z");
        let mut plats = Map::new();
        for (k, file) in [
            ("windows-x86_64", "Anything.Downloader_0.9.0_x64-setup.exe"),
            (
                "windows-x86_64-nsis",
                "Anything.Downloader_0.9.0_x64-setup.exe",
            ),
            ("darwin-aarch64", "Anything.Downloader_aarch64.app.tar.gz"),
            (
                "darwin-aarch64-app",
                "Anything.Downloader_aarch64.app.tar.gz",
            ),
            ("linux-x86_64", "Anything.Downloader_0.9.0_amd64.AppImage"),
            (
                "linux-x86_64-appimage",
                "Anything.Downloader_0.9.0_amd64.AppImage",
            ),
        ] {
            plats.insert(
                k.to_string(),
                json!({
                    "signature": "SIG",
                    "url": format!("https://github.com/CavinHuang/any-downloader/releases/download/v0.9.0/{file}"),
                }),
            );
        }
        let doc = build_latest_json("0.9.0", "notes", "2027-01-01T00:00:00Z", plats);
        assert_eq!(doc["version"], "0.9.0");
        assert_eq!(doc["platforms"].as_object().unwrap().len(), 6);
        assert_eq!(
            doc["platforms"]["windows-x86_64"]["url"],
            "https://github.com/CavinHuang/any-downloader/releases/download/v0.9.0/Anything.Downloader_0.9.0_x64-setup.exe"
        );
    }
}
