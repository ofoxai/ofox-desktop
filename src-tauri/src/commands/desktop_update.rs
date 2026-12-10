//! Client verification for the self-hosted desktop update channel.

use base64::{engine::general_purpose::STANDARD, Engine};
use reqwest::{Client, Response};
use ring::signature::{UnparsedPublicKey, ED25519};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, path::PathBuf, time::Duration};
use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;
use tokio::io::{AsyncSeekExt, AsyncWriteExt};

const UPDATE_ORIGIN: &str = "https://desktop.ofox.ai";
const MAX_MANIFEST_BYTES: usize = 128 * 1024;
const MAX_INSTALLER_BYTES: u64 = 1024 * 1024 * 1024;
const SIGNING_KEY: Option<&str> = option_env!("OFOX_UPDATE_PUBLIC_KEY");
static DOWNLOAD: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

#[derive(Deserialize)]
struct SignedManifest {
    manifest: String,
    signature: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateManifest {
    version: Version,
    #[serde(default, alias = "pub_date")]
    pub_date: Option<String>,
    notes: Option<String>,
    downloads: HashMap<String, String>,
    sha256: HashMap<String, String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    has_update: bool,
    current_version: String,
    latest_version: String,
    download_url: Option<String>,
    notes: Option<String>,
    pub_date: Option<String>,
}

struct Installer {
    name: String,
    extension: &'static str,
    url: String,
    sha256: String,
}

impl UpdateManifest {
    fn installer(&self, platform: &str) -> Option<Installer> {
        let (directory, extension) = match platform {
            "darwin-aarch64" => ("mac/arm", "dmg"),
            "windows-x86_64" => ("windows/x64", "exe"),
            _ => return None,
        };
        let name = format!("ofox_desktop_{}.{extension}", self.version);
        let url = format!("{UPDATE_ORIGIN}/release/{directory}/{name}");
        let sha256 = self.sha256.get(platform)?;
        if self.downloads.get(platform) != Some(&url)
            || sha256.len() != 64
            || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return None;
        }
        Some(Installer {
            name,
            extension,
            url,
            sha256: sha256.to_ascii_lowercase(),
        })
    }
}

fn verify_manifest(bytes: &[u8], public_key: &str) -> Result<UpdateManifest, String> {
    const ERROR: &str = "desktop_update_manifest_invalid";
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(ERROR.into());
    }
    let signed: SignedManifest = serde_json::from_slice(bytes).map_err(|_| ERROR)?;
    let manifest = STANDARD.decode(signed.manifest).map_err(|_| ERROR)?;
    let signature = STANDARD.decode(signed.signature).map_err(|_| ERROR)?;
    let public_key = STANDARD.decode(public_key.trim()).map_err(|_| ERROR)?;
    UnparsedPublicKey::new(&ED25519, public_key)
        .verify(&manifest, &signature)
        .map_err(|_| ERROR)?;
    serde_json::from_slice(&manifest).map_err(|_| ERROR.into())
}

async fn load_update(client: &Client) -> Result<UpdateManifest, String> {
    let public_key = SIGNING_KEY.ok_or("desktop_update_not_configured")?;
    let mut response = client
        .get(format!("{UPDATE_ORIGIN}/latest.signed.json"))
        .header("User-Agent", "ofox-desktop")
        .send()
        .await
        .map_err(|_| "desktop_update_manifest_unavailable")?;
    if !response.status().is_success() {
        return Err("desktop_update_manifest_unavailable".into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| "desktop_update_manifest_unavailable")?
    {
        if chunk.len() > MAX_MANIFEST_BYTES.saturating_sub(bytes.len()) {
            return Err("desktop_update_manifest_invalid".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    verify_manifest(&bytes, public_key)
}

fn client() -> Result<Client, String> {
    crate::proxy::http_client::no_redirect_client()
        .map_err(|_| "desktop_update_network_unavailable".into())
}

fn platform_key() -> String {
    let platform = match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    };
    format!("{platform}-{}", std::env::consts::ARCH)
}

fn current_version() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo requires a valid package version")
}

#[tauri::command]
pub async fn check_for_updates() -> Result<UpdateCheckResult, String> {
    let manifest = load_update(&client()?).await?;
    let current = current_version();
    let installer = (manifest.version > current)
        .then(|| manifest.installer(&platform_key()))
        .flatten();
    Ok(UpdateCheckResult {
        has_update: installer.is_some(),
        current_version: current.to_string(),
        latest_version: manifest.version.to_string(),
        download_url: installer.map(|installer| installer.url),
        notes: manifest.notes,
        pub_date: manifest.pub_date,
    })
}

/// Save only bytes checked against the digest from the authenticated manifest.
/// The renderer supplies only the version it showed to the user.
#[tauri::command]
pub async fn download_desktop_update(app: AppHandle, version: String) -> Result<bool, String> {
    let _download = DOWNLOAD
        .try_acquire()
        .map_err(|_| "desktop_update_download_in_progress")?;
    let client = client()?;
    let manifest = load_update(&client).await?;
    if manifest.version <= current_version() || manifest.version.to_string() != version {
        return Err("desktop_update_changed".into());
    }
    let installer = manifest
        .installer(&platform_key())
        .ok_or("desktop_update_installer_missing")?;
    let response = client
        .get(installer.url)
        .timeout(Duration::from_secs(900))
        .send()
        .await
        .map_err(|_| "desktop_update_download_failed")?;
    let file = verify_download(response, &installer.sha256).await?;
    let name = installer.name;
    let extension = installer.extension;
    let path = tauri::async_runtime::spawn_blocking(move || {
        app.dialog()
            .file()
            .set_file_name(&name)
            .add_filter("Ofox Desktop", &[extension])
            .blocking_save_file()
            .map(|file| file.into_path().map_err(|_| "desktop_update_save_failed"))
            .transpose()
    })
    .await
    .map_err(|_| "desktop_update_save_failed")??;
    let Some(path) = path else {
        return Ok(false);
    };
    save_verified_installer(path, file).await?;
    Ok(true)
}

async fn verify_download(mut response: Response, expected: &str) -> Result<std::fs::File, String> {
    const ERROR: &str = "desktop_update_download_failed";
    if !response.status().is_success()
        || response
            .content_length()
            .is_some_and(|size| size > MAX_INSTALLER_BYTES)
    {
        return Err(ERROR.into());
    }
    let temporary = tempfile::tempfile().map_err(|_| ERROR)?;
    let mut file = tokio::fs::File::from_std(temporary);
    let mut bytes = 0;
    let mut sha256 = Sha256::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| ERROR)? {
        bytes += chunk.len() as u64;
        if bytes > MAX_INSTALLER_BYTES {
            return Err(ERROR.into());
        }
        sha256.update(&chunk);
        file.write_all(&chunk).await.map_err(|_| ERROR)?;
    }
    if bytes == 0 || format!("{:x}", sha256.finalize()) != expected {
        return Err("desktop_update_installer_invalid".into());
    }
    file.seek(std::io::SeekFrom::Start(0))
        .await
        .map_err(|_| ERROR)?;
    Ok(file.into_std().await)
}

async fn save_verified_installer(path: PathBuf, mut file: std::fs::File) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::config::atomic_copy_internet_download(&path, &mut file)
            .map_err(|_| "desktop_update_save_failed".to_string())
    })
    .await
    .map_err(|_| "desktop_update_save_failed".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::{
        rand::SystemRandom,
        signature::{Ed25519KeyPair, KeyPair},
    };

    const MANIFEST: &[u8] = br#"{
        "version":"2.0.0",
        "pubDate":"2026-12-10T00:00:00Z",
        "downloads":{
            "windows-x86_64":"https://desktop.ofox.ai/release/windows/x64/ofox_desktop_2.0.0.exe",
            "darwin-aarch64":"https://desktop.ofox.ai/release/mac/arm/ofox_desktop_1.5.5.dmg"
        },
        "sha256":{
            "windows-x86_64":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "darwin-aarch64":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
        }
    }"#;

    fn sign(manifest: &[u8]) -> (Vec<u8>, String) {
        let random = SystemRandom::new();
        let private = Ed25519KeyPair::generate_pkcs8(&random).unwrap();
        let pair = Ed25519KeyPair::from_pkcs8(private.as_ref()).unwrap();
        let envelope = serde_json::json!({
            "manifest": STANDARD.encode(manifest),
            "signature": STANDARD.encode(pair.sign(manifest).as_ref())
        });
        (
            serde_json::to_vec(&envelope).unwrap(),
            STANDARD.encode(pair.public_key().as_ref()),
        )
    }

    #[test]
    fn manifest_must_be_signed_by_the_pinned_key() {
        let (envelope, key) = sign(MANIFEST);
        assert!(verify_manifest(&envelope, &key).is_ok());
        let (_, other_key) = sign(MANIFEST);
        assert!(verify_manifest(&envelope, &other_key).is_err());
        assert!(verify_manifest(MANIFEST, &key).is_err());
        let mut changed: serde_json::Value = serde_json::from_slice(&envelope).unwrap();
        let mut payload = MANIFEST.to_vec();
        payload.push(b' ');
        changed["manifest"] = STANDARD.encode(payload).into();
        assert!(verify_manifest(&serde_json::to_vec(&changed).unwrap(), &key).is_err());
    }

    #[test]
    fn installer_requires_the_current_platform_version_origin_and_digest() {
        let (envelope, key) = sign(MANIFEST);
        let mut manifest = verify_manifest(&envelope, &key).unwrap();
        assert!(manifest.installer("windows-x86_64").is_some());
        assert!(manifest.installer("darwin-aarch64").is_none());
        assert!(manifest.installer("linux-x86_64").is_none());
        manifest.downloads.insert(
            "windows-x86_64".into(),
            "https://example.test/ofox_desktop_2.0.0.exe".into(),
        );
        assert!(manifest.installer("windows-x86_64").is_none());
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn saved_installer_has_internet_download_metadata() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("installer.fixture");
        crate::config::atomic_copy_internet_download(&path, &mut &b"fixture"[..]).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"fixture");
        #[cfg(windows)]
        {
            let mut stream = path.into_os_string();
            stream.push(":Zone.Identifier");
            assert!(std::fs::read_to_string(stream)
                .unwrap()
                .contains("ZoneId=3"));
        }
        #[cfg(target_os = "macos")]
        {
            let result = std::process::Command::new("/usr/bin/xattr")
                .args(["-p", "com.apple.quarantine"])
                .arg(path)
                .output()
                .unwrap();
            assert!(result.status.success());
            assert!(String::from_utf8_lossy(&result.stdout).contains("Ofox Desktop"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn installer_does_not_write_through_a_selected_symbolic_link() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("original");
        let selection = directory.path().join("selection");
        crate::config::atomic_write(&target, b"original").unwrap();
        std::os::unix::fs::symlink(&target, &selection).unwrap();
        assert!(
            crate::config::atomic_copy_internet_download(&selection, &mut &b"installer"[..])
                .is_err()
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"original");
    }

    #[tokio::test]
    async fn installer_body_must_match_the_signed_digest() {
        use std::io::Read;
        use wiremock::matchers::path;
        use wiremock::{Mock, MockServer, ResponseTemplate};

        let server = MockServer::start().await;
        Mock::given(path("/fixture"))
            .respond_with(ResponseTemplate::new(200).set_body_string("installer fixture"))
            .mount(&server)
            .await;
        let client = Client::builder().no_proxy().build().unwrap();
        let url = format!("{}/fixture", server.uri());
        let expected = format!("{:x}", Sha256::digest(b"installer fixture"));
        let response = client.get(&url).send().await.unwrap();
        let mut file = verify_download(response, &expected).await.unwrap();
        let mut verified = String::new();
        file.read_to_string(&mut verified).unwrap();
        assert_eq!(verified, "installer fixture");
        let response = client.get(&url).send().await.unwrap();
        assert!(verify_download(response, &"0".repeat(64)).await.is_err());
    }
}
