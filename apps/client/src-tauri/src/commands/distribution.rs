use anyhow::{ensure, Context, Result};
use ring::signature::{UnparsedPublicKey, ECDSA_P256_SHA256_FIXED};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tempfile::NamedTempFile;

const PUBLIC_KEY: &[u8] = include_bytes!("../../update-public.bin");
const CURRENT: &str = env!("CARGO_PKG_VERSION");
const CLOUD_VERSION: &str = "2026.12.2";
const CLOUD_SHA: &str = "6957105acaf646bd45a85f651057bde93738a7124dc41d6324f8abfe530a7264";
const MIB: usize = 1024 * 1024;

fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(300))
        .user_agent(concat!("FluxShare/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::custom(|a| {
            if a.previous().len() < 5
                && a.url().scheme() == "https"
                && matches!(
                    a.url().host_str(),
                    Some(
                        "github.com"
                            | "api.github.com"
                            | "release-assets.githubusercontent.com"
                            | "objects.githubusercontent.com"
                    )
                )
            {
                a.follow()
            } else {
                a.stop()
            }
        }))
        .build()?)
}

async fn fetch_to(
    client: &reqwest::Client,
    url: &str,
    cap: usize,
    out: &mut (impl tokio::io::AsyncWrite + Unpin),
    mut progress: impl FnMut(u8),
) -> Result<()> {
    use tokio::io::AsyncWriteExt;
    let mut response = client.get(url).send().await?.error_for_status()?;
    ensure!(response.status() == 200, "Unexpected response");
    let len = response.content_length().unwrap_or_default();
    ensure!(len <= cap as u64, "Artifact too large");
    let mut count = 0u64;
    let mut last = 0;
    progress(0);
    while let Some(chunk) = response.chunk().await? {
        count += chunk.len() as u64;
        ensure!(count <= cap as u64, "Download limit exceeded");
        out.write_all(&chunk).await?;
        if let Some(percent) = (count * 100).checked_div(len) {
            let percent = percent.min(99) as u8;
            if percent != last {
                progress(percent);
                last = percent;
            }
        }
    }
    out.flush().await?;
    ensure!(
        count > 0 && (len == 0 || len == count),
        "Incomplete download"
    );
    Ok(())
}
async fn fetch(client: &reqwest::Client, url: &str, cap: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    fetch_to(client, url, cap, &mut data, |_| {}).await?;
    Ok(data)
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    digest: Option<String>,
}
async fn latest(c: &reqwest::Client, repo: &str) -> Result<Release> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let data = tokio::time::timeout(Duration::from_secs(8), fetch(c, &url, 2 * MIB)).await??;
    let release: Release = serde_json::from_slice(&data)?;
    ensure!(!release.draft && !release.prerelease, "Not stable");
    Ok(release)
}
fn stable(tag: &str) -> Result<Version> {
    let v = Version::parse(tag)?;
    ensure!(
        v.pre.is_empty() && v.build.is_empty(),
        "Expected stable release"
    );
    Ok(v)
}
fn cloud_release(r: &Release) -> Result<(&str, &str)> {
    let tag = &r.tag_name;
    ensure!(stable(tag)? > stable(CLOUD_VERSION)?, "No newer component");
    let digest = r
        .assets
        .iter()
        .find(|a| a.name == "cloudflared-windows-amd64.exe")
        .and_then(|a| a.digest.as_deref())
        .and_then(|s| s.strip_prefix("sha256:"))
        .context("Missing GitHub digest")?;
    ensure!(
        digest.len() == 64 && digest.bytes().all(|x| x.is_ascii_hexdigit()),
        "Invalid digest"
    );
    Ok((tag, digest))
}
fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn valid(path: &Path, digest: &str) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    if !file
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= 128 * MIB as u64)
    {
        return false;
    }
    let mut state = Sha256::new();
    std::io::copy(&mut file, &mut state).is_ok() && format!("{:x}", state.finalize()) == digest
}
fn store_component(path: &Path, temp: NamedTempFile, digest: &str) -> Result<()> {
    ensure!(valid(temp.path(), digest), "Cloudflared SHA-256 mismatch");
    temp.as_file().sync_all()?;
    temp.persist(path)?;
    Ok(())
}
async fn ensure_cloud(
    c: &reqwest::Client,
    dir: &Path,
    system: Option<&Path>,
    version: &str,
    digest: &str,
    progress: &mut impl FnMut(u8),
) -> Result<PathBuf> {
    let target = dir.join(format!("cloudflared-{version}.exe"));
    if valid(&target, digest) {
        return Ok(target);
    }
    if let Some(path) = system.filter(|p| valid(p, digest)) {
        return Ok(path.to_owned());
    }
    let url = format!(
        "https://github.com/cloudflare/cloudflared/releases/download/{version}/cloudflared-windows-amd64.exe"
    );
    fs::create_dir_all(dir)?;
    let temp = NamedTempFile::new_in(dir)?;
    let mut output =
        tokio::io::BufWriter::with_capacity(256 * 1024, tokio::fs::File::from_std(temp.reopen()?));
    fetch_to(c, &url, 128 * MIB, &mut output, &mut *progress).await?;
    drop(output);
    store_component(&target, temp, digest)?;
    progress(100);
    Ok(target)
}
pub async fn cloudflared(mut progress: impl FnMut(u8)) -> Result<PathBuf> {
    ensure!(
        cfg!(all(windows, target_arch = "x86_64")),
        "Requires Windows x64"
    );
    let dir = std::env::var_os("FLUXSHARE_DATA_DIR")
        .map(PathBuf::from)
        .or_else(|| dirs::data_local_dir().map(|p| p.join("FluxShare")))
        .context("No local data directory")?
        .join("bin");
    let system = which::which("cloudflared.exe").ok();
    let c = client()?;
    // Cache only verified release metadata for this process. Each use still
    // hashes the selected executable. An unavailable API falls back to the pin.
    static LATEST: tokio::sync::OnceCell<Option<Release>> = tokio::sync::OnceCell::const_new();
    let latest_release = LATEST
        .get_or_init(|| async { latest(&c, "cloudflare/cloudflared").await.ok() })
        .await;
    if let Some(r) = latest_release {
        if let Ok((version, digest)) = cloud_release(r) {
            if let Ok(path) =
                ensure_cloud(&c, &dir, system.as_deref(), version, digest, &mut progress).await
            {
                return Ok(path);
            }
        }
    }
    ensure_cloud(
        &c,
        &dir,
        system.as_deref(),
        CLOUD_VERSION,
        CLOUD_SHA,
        &mut progress,
    )
    .await
}

struct Pending {
    version: Version,
    data: Vec<u8>,
}
#[derive(Clone, Default)]
pub struct Updates {
    busy: Arc<tokio::sync::Mutex<()>>,
    pending: Arc<parking_lot::Mutex<Option<Pending>>>,
    epoch: Arc<std::sync::atomic::AtomicU64>,
}
fn verify(key: &[u8], version: &Version, data: &[u8], sig: &[u8]) -> Result<()> {
    ensure!(data.starts_with(b"MZ"), "Invalid executable");
    let message = format!("FluxShare/windows-x64/v{version}/{}", hash(data));
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, key)
        .verify(message.as_bytes(), sig)
        .map_err(|_| anyhow::anyhow!("Invalid release signature"))
}
async fn download_update(current: &str) -> Result<Option<Pending>> {
    let c = client()?;
    let r = latest(&c, "GlxV/fluxshare").await?;
    let version = stable(
        r.tag_name
            .strip_prefix('v')
            .context("Invalid release tag")?,
    )?;
    if version <= stable(current)? {
        return Ok(None);
    }
    let url =
        format!("https://github.com/GlxV/fluxshare/releases/download/v{version}/FluxShare.exe");
    let sig = fetch(&c, &format!("{url}.sig"), 64).await?;
    let data = fetch(&c, &url, 64 * MIB).await?;
    verify(PUBLIC_KEY, &version, &data, &sig)?;
    Ok(Some(Pending { version, data }))
}
#[tauri::command]
pub fn cancel_update(state: tauri::State<'_, Updates>) {
    state
        .epoch
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    state.pending.lock().take();
}
#[tauri::command]
pub async fn check_update(state: tauri::State<'_, Updates>) -> Result<Option<String>, String> {
    let epoch = state.epoch.load(std::sync::atomic::Ordering::SeqCst);
    let _guard = state.busy.lock().await;
    if let Some(p) = state.pending.lock().as_ref() {
        return Ok(Some(p.version.to_string()));
    }
    let pending = download_update(CURRENT).await.map_err(|e| {
        tracing::warn!(?e, "update_check");
        "Update unavailable".to_string()
    })?;
    let result = pending.as_ref().map(|p| p.version.to_string());
    let mut slot = state.pending.lock();
    if state.epoch.load(std::sync::atomic::Ordering::SeqCst) != epoch {
        return Ok(None);
    }
    *slot = pending;
    Ok(result)
}

// Keep the installed executable in place until the verified download is
// complete. On Windows a running image can be renamed but not overwritten.
fn replace(exe: &Path, pending: &Pending) -> Result<()> {
    let folder = exe.parent().context("Missing app directory")?;
    let mut next = NamedTempFile::new_in(folder)?;
    next.write_all(&pending.data)?;
    next.as_file().sync_all()?;
    let previous = folder.join(format!(".FluxShare-{}.previous", CURRENT));
    ensure!(!previous.exists(), "Backup path occupied");
    fs::rename(exe, &previous)?;
    if let Err(e) = next.persist_noclobber(exe) {
        fs::rename(&previous, exe).context("Restoring previous executable")?;
        return Err(e.into());
    }
    #[cfg(windows)]
    {
        use winreg::{enums::*, RegKey};
        if let Ok(reg) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall\FluxShare",
            KEY_READ | KEY_WRITE,
        ) {
            if let Ok(location) = reg.get_value::<String, _>("InstallLocation") {
                if Path::new(location.trim_matches('"')) == folder {
                    let _ = reg.set_value("DisplayVersion", &pending.version.to_string());
                }
            }
        }
    }
    Ok(())
}
impl Updates {
    pub fn apply_on_exit(&self) {
        if let Some(pending) = self.pending.lock().take() {
            if let Err(e) = std::env::current_exe()
                .map_err(anyhow::Error::from)
                .and_then(|exe| replace(&exe, &pending))
            {
                tracing::error!(?e, "update_install_failed");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn component_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("cloudflared.exe");
        let staged = |bytes: &[u8]| {
            let mut temp = NamedTempFile::new_in(dir.path()).unwrap();
            temp.write_all(bytes).unwrap();
            temp
        };
        let digest = hash(b"ok");
        fs::write(&file, b"partial").unwrap();
        assert!(!valid(&file, &digest));
        assert!(store_component(&file, staged(b"tampered"), &digest).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"partial");
        store_component(&file, staged(b"ok"), &digest).unwrap();
        assert!(valid(&file, &digest));
    }
    #[test]
    fn cloud_metadata_requires_a_newer_version_and_digest() {
        let mut release = Release {
            tag_name: "2030.1.1".into(),
            draft: false,
            prerelease: false,
            assets: vec![Asset {
                name: "cloudflared-windows-amd64.exe".into(),
                digest: None,
            }],
        };
        assert!(cloud_release(&release).is_err());
        release.assets[0].digest = Some("sha256:broken".into());
        assert!(cloud_release(&release).is_err());
        release.assets[0].digest = Some(format!("sha256:{CLOUD_SHA}"));
        assert_eq!(cloud_release(&release).unwrap(), ("2030.1.1", CLOUD_SHA));
        release.tag_name = CLOUD_VERSION.into();
        assert!(cloud_release(&release).is_err());
    }
    #[test]
    fn require_stable_release() {
        for v in ["../etc", "0", "1.0.0-rc1", "1.2.3+build"] {
            assert!(stable(v).is_err())
        }
        assert!(stable("3.10.0").unwrap() > stable("3.9.0").unwrap());
    }
    #[test]
    fn signature_binds_version_and_binary() {
        use ring::{
            rand::SystemRandom,
            signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING},
        };
        let rng = SystemRandom::new();
        let alg = &ECDSA_P256_SHA256_FIXED_SIGNING;
        let pk = EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
        let pair = EcdsaKeyPair::from_pkcs8(alg, pk.as_ref(), &rng).unwrap();
        let data = b"MZ example";
        let sig = pair
            .sign(
                &rng,
                format!("FluxShare/windows-x64/v3.2.0/{}", hash(data)).as_bytes(),
            )
            .unwrap();
        let version = stable("3.2.0").unwrap();
        let key = pair.public_key().as_ref();
        assert!(verify(key, &version, data, sig.as_ref()).is_ok());
        assert!(verify(key, &version, b"MZ edited", sig.as_ref()).is_err());
        assert!(verify(key, &stable("4.0.0").unwrap(), data, sig.as_ref()).is_err());
        assert!(verify(PUBLIC_KEY, &version, data, sig.as_ref()).is_err());
    }
    #[test]
    fn replace_preserves_previous_version() {
        let d = tempfile::tempdir().unwrap();
        let exe = d.path().join("FluxShare.exe");
        fs::write(&exe, b"old").unwrap();
        let p = Pending {
            version: stable("3.2.0").unwrap(),
            data: b"new".to_vec(),
        };
        replace(&exe, &p).unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new");
        assert_eq!(
            fs::read(d.path().join(format!(".FluxShare-{}.previous", CURRENT))).unwrap(),
            b"old"
        );
        assert!(replace(&exe, &p).is_err());
    }
    #[tokio::test]
    #[ignore = "network access to GitHub, downloads official Windows binary"]
    async fn official_download() {
        let c = client().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mut n = 0;
        let path = ensure_cloud(
            &c,
            dir.path(),
            None,
            CLOUD_VERSION,
            CLOUD_SHA,
            &mut |percent| n = percent,
        )
        .await
        .unwrap();
        assert_eq!(n, 100);
        assert!(valid(&path, CLOUD_SHA));
        let cached = ensure_cloud(&c, dir.path(), None, CLOUD_VERSION, CLOUD_SHA, &mut |_| {
            panic!("downloaded twice")
        })
        .await
        .unwrap();
        assert_eq!(cached, path);
        let output = std::process::Command::new(path)
            .arg("--version")
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&output.stdout).contains(CLOUD_VERSION));
        let latest = latest(&c, "GlxV/fluxshare").await.unwrap();
        let version = latest.tag_name.strip_prefix('v').unwrap();
        assert!(download_update(version).await.unwrap().is_none());
    }
    #[test]
    #[ignore = "Runs only inside the isolated updater test child"]
    fn replace_running_test_copy() {
        let exe = std::env::current_exe().unwrap();
        let expected = PathBuf::from(std::env::var_os("FLUXSHARE_UPDATER_TEST_CHILD").unwrap());
        assert_eq!(
            exe.canonicalize().unwrap(),
            expected.canonicalize().unwrap()
        );
        assert_eq!(exe.file_name().unwrap(), "FluxShare-QA.exe");
        let path = std::env::var("FLUXSHARE_TEST_PACKAGE").unwrap();
        let data = fs::read(&path).unwrap();
        let version = stable(CURRENT).unwrap();
        verify(
            PUBLIC_KEY,
            &version,
            &data,
            &fs::read(format!("{path}.sig")).unwrap(),
        )
        .unwrap();
        let updates = Updates::default();
        *updates.pending.lock() = Some(Pending { version, data });
        updates.apply_on_exit();
    }
    #[test]
    #[ignore = "needs a signed release"]
    fn verify_package() {
        let path = std::env::var("FLUXSHARE_TEST_PACKAGE").unwrap();
        verify(
            PUBLIC_KEY,
            &stable(CURRENT).unwrap(),
            &fs::read(&path).unwrap(),
            &fs::read(format!("{path}.sig")).unwrap(),
        )
        .unwrap();
        let temp = tempfile::tempdir().unwrap();
        let test_exe = temp.path().join("FluxShare-QA.exe");
        fs::copy(std::env::current_exe().unwrap(), &test_exe).unwrap();
        let child = std::process::Command::new(&test_exe)
            .env("FLUXSHARE_UPDATER_TEST_CHILD", &test_exe)
            .args(["replace_running_test_copy", "--ignored", "--nocapture"])
            .status()
            .unwrap();
        assert!(child.success());
        assert_eq!(
            hash(&fs::read(test_exe).unwrap()),
            hash(&fs::read(path).unwrap())
        );
    }
}
