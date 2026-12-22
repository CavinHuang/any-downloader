use anyhow::{ensure, Result};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use minisign_verify::{PublicKey, Signature};
use tauri_plugin_updater::Update;

fn decode(value: &str) -> Result<String> {
    Ok(String::from_utf8(STANDARD.decode(value.trim())?)?)
}

// Update::install assumes the caller already verified the exact bytes being installed.
// Require the signed version emitted by our release pipeline on every platform.
fn verify(bytes: &[u8], signature: &str, version: &str) -> Result<()> {
    let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))?;
    let key = config["plugins"]["updater"]["pubkey"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("missing updater public key"))?;
    let key = PublicKey::decode(&decode(key)?)?;
    let signature = Signature::decode(&decode(signature)?)?;
    key.verify(bytes, &signature, true)?;
    let signed = signature
        .trusted_comment()
        .split('\t')
        .find_map(|entry| entry.strip_prefix("version:"));
    ensure!(
        signed == Some(version),
        "update signature does not match announced version"
    );
    Ok(())
}

pub async fn install(
    engine: &dl_engine::Engine,
    update: &Update,
    progress: impl FnMut(u64, Option<u64>),
) -> Result<()> {
    let url = &update.download_url;
    ensure!(
        url.origin().ascii_serialization() == "https://github.com"
            && url.path().starts_with(&format!(
                "/CavinHuang/any-downloader/releases/download/v{}/",
                update.version
            )),
        "unexpected update source"
    );
    let staging = tempfile::tempdir()?;
    let path = engine
        .download_artifact(url.as_str(), staging.path(), progress)
        .await?;
    let signature = update.signature.clone();
    let version = update.version.clone();
    let bytes = tokio::task::spawn_blocking(move || -> Result<_> {
        let bytes = std::fs::read(path)?;
        verify(&bytes, &signature, &version)?;
        Ok(bytes)
    })
    .await??;
    // On Windows install may exit the process without dropping local variables.
    drop(staging);
    update.install(bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_signature_is_rejected() {
        assert!(verify(b"invalid", "AAAA", "0.8.1").is_err());
    }

    #[tokio::test]
    #[ignore = "downloads a release using AD_UPDATE_MANIFEST and AD_UPDATE_PLATFORM, never installs"]
    async fn check_release_artifact() {
        let manifest = std::fs::read(std::env::var("AD_UPDATE_MANIFEST").unwrap()).unwrap();
        let manifest: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
        let version = manifest["version"].as_str().unwrap();
        let platform = &manifest["platforms"][std::env::var("AD_UPDATE_PLATFORM").unwrap()];
        let sig = platform["signature"].as_str().unwrap();
        let url = platform["url"].as_str().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let engine = dl_engine::Engine::open(&dir.path().join("test.db"))
            .await
            .unwrap();
        let staging = tempfile::tempdir().unwrap();
        let file = engine
            .download_artifact(url, staging.path(), |_, _| {})
            .await
            .unwrap();
        let mut data = std::fs::read(file).unwrap();
        verify(&data, sig, version).unwrap();
        assert!(verify(&data, sig, "0.0.0").is_err());
        data[0] ^= 1;
        assert!(verify(&data, sig, version).is_err());
    }
}
