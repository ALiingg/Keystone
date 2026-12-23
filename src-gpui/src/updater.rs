//! In-app GitHub Releases auto-updater for Keystone.
//!
//! Features:
//! - Checks `latest.json` on GitHub Releases (with fallback to GitHub REST API `/releases/latest`)
//! - Optional proxy/mirror URL prefix for users behind restricted networks
//! - Strict SemVer comparison (`semver::Version`) to prevent accidental downgrades
//! - Streaming HTTPS download with real-time byte progress updates
//! - Mandatory SHA-256 verification when hash is present in `latest.json`
//! - Dual-mode installation:
//!   - **Installed mode** (`uninstall.exe` beside `keystone.exe`): launches NSIS `Keystone_<ver>_x64-setup.exe /S /RELAUNCH /D=<dir>`
//!   - **Portable mode**: swaps `keystone.exe` atomically after current process exits and relaunches with `--updated`

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GITHUB_REPO: &str = "ALiingg/Keystone";
const LATEST_MANIFEST_URL: &str =
    "https://github.com/ALiingg/Keystone/releases/latest/download/latest.json";
const GITHUB_API_LATEST_URL: &str =
    "https://api.github.com/repos/ALiingg/Keystone/releases/latest";
const MAX_INSTALLER_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateManifest {
    pub version: String,
    #[serde(default)]
    pub pub_date: Option<String>,
    #[serde(default)]
    pub notes: String,
    pub installer_url: String,
    #[serde(default)]
    pub installer_sha256: Option<String>,
    #[serde(default)]
    pub installer_size: Option<u64>,
    #[serde(default)]
    pub portable_url: Option<String>,
    #[serde(default)]
    pub portable_sha256: Option<String>,
}

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub version: String,
    pub pub_date: Option<String>,
    pub notes: String,
    pub download_url: String,
    pub expected_sha256: Option<String>,
    pub total_bytes: Option<u64>,
    pub is_installer: bool,
    pub release_page_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallMode {
    Installed(PathBuf),
    Portable(PathBuf),
}

impl InstallMode {
    pub fn detect() -> Self {
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("keystone.exe"));
        let dir = exe
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        if dir.join("uninstall.exe").is_file() {
            Self::Installed(dir)
        } else {
            Self::Portable(exe)
        }
    }

    pub fn label_zh(&self) -> &'static str {
        match self {
            Self::Installed(_) => "安装版 (NSIS 静默升级)",
            Self::Portable(_) => "便携版 (原位热替换升级)",
        }
    }

    pub fn is_installed(&self) -> bool {
        matches!(self, Self::Installed(_))
    }
}

#[derive(Debug, Clone)]
pub enum UpdatePhase {
    Idle,
    Checking,
    UpToDate { checked_at: String },
    Available(UpdateInfo),
    Downloading {
        info: UpdateInfo,
        downloaded: u64,
        total: Option<u64>,
    },
    ReadyToInstall {
        info: UpdateInfo,
        file_path: PathBuf,
        verified_sha256: bool,
    },
    Error(String),
}

#[derive(Debug, Clone)]
pub enum DownloadProgress {
    Bytes { downloaded: u64, total: Option<u64> },
    Done { file_path: PathBuf, verified_sha256: bool },
    Failed(String),
}

fn build_client(timeout: Duration) -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .https_only(true)
        .timeout(timeout)
        .user_agent(format!("Keystone/{CURRENT_VERSION}"))
        .build()
        .context("创建 HTTPS 客户端失败")
}

fn apply_proxy_prefix(url: &str, proxy_prefix: &str) -> String {
    let prefix = proxy_prefix.trim();
    if prefix.is_empty() {
        return url.to_string();
    }
    let clean_prefix = prefix.trim_end_matches('/');
    format!("{clean_prefix}/{url}")
}

pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    let cur = semver::Version::parse(current.trim().trim_start_matches('v'));
    let cand = semver::Version::parse(candidate.trim().trim_start_matches('v'));
    match (cur, cand) {
        (Ok(a), Ok(b)) => b > a,
        _ => false,
    }
}

pub fn updates_cache_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("TEMP").map(PathBuf::from))
        .unwrap_or_else(std::env::temp_dir);
    base.join("Keystone").join("updates")
}

/// Check GitHub Releases for a newer Keystone release.
/// First tries `latest.json` (which contains SHA256 hashes & both installer/portable URLs),
/// then falls back to GitHub REST API `/releases/latest`.
pub async fn check_for_updates(
    mode: &InstallMode,
    proxy_prefix: &str,
) -> Result<Option<UpdateInfo>> {
    let client = build_client(Duration::from_secs(18))?;

    // 1. Try signed/hashed `latest.json` attached to GitHub Releases
    let manifest_url = apply_proxy_prefix(LATEST_MANIFEST_URL, proxy_prefix);
    if let Ok(resp) = client.get(&manifest_url).send().await {
        if resp.status().is_success() {
            if let Ok(manifest) = resp.json::<UpdateManifest>().await {
                if !is_newer_version(CURRENT_VERSION, &manifest.version) {
                    return Ok(None);
                }
                let ver = manifest.version.trim_start_matches('v').to_string();
                let use_portable =
                    !mode.is_installed() && manifest.portable_url.as_deref().is_some_and(|u| !u.is_empty());
                let (download_url, expected_sha256, is_installer) = if use_portable {
                    (
                        manifest.portable_url.clone().unwrap(),
                        manifest.portable_sha256.clone(),
                        false,
                    )
                } else {
                    (
                        manifest.installer_url.clone(),
                        manifest.installer_sha256.clone(),
                        true,
                    )
                };
                return Ok(Some(UpdateInfo {
                    release_page_url: format!(
                        "https://github.com/{GITHUB_REPO}/releases/tag/v{ver}"
                    ),
                    version: ver,
                    pub_date: manifest.pub_date,
                    notes: manifest.notes,
                    download_url,
                    expected_sha256,
                    total_bytes: if is_installer {
                        manifest.installer_size
                    } else {
                        None
                    },
                    is_installer,
                }));
            }
        }
    }

    // 2. Fallback: GitHub REST API `/repos/ALiingg/Keystone/releases/latest`
    let resp = client
        .get(GITHUB_API_LATEST_URL)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .context("连接 GitHub Releases 失败（如网络受限可在设置中配置更新镜像前缀）")?;

    if !resp.status().is_success() {
        bail!("GitHub API 返回状态码 {}", resp.status());
    }

    #[derive(Deserialize)]
    struct GhAsset {
        name: String,
        browser_download_url: String,
        size: u64,
    }
    #[derive(Deserialize)]
    struct GhRelease {
        tag_name: String,
        #[serde(default)]
        body: Option<String>,
        #[serde(default)]
        published_at: Option<String>,
        #[serde(default)]
        html_url: Option<String>,
        #[serde(default)]
        assets: Vec<GhAsset>,
    }

    let rel: GhRelease = resp.json().await.context("解析 GitHub Release JSON 失败")?;
    let ver = rel.tag_name.trim_start_matches('v').to_string();
    if !is_newer_version(CURRENT_VERSION, &ver) {
        return Ok(None);
    }

    let installer_asset = rel
        .assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase().ends_with("-setup.exe"));
    let portable_asset = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("keystone.exe"));

    let chosen = if mode.is_installed() {
        installer_asset.or(portable_asset)
    } else {
        portable_asset.or(installer_asset)
    }
    .ok_or_else(|| anyhow!("发现新版本 v{ver}，但该 Release 尚未包含 Windows 可执行文件"))?;

    let is_installer = chosen.name.to_ascii_lowercase().ends_with("-setup.exe");

    Ok(Some(UpdateInfo {
        release_page_url: rel
            .html_url
            .unwrap_or_else(|| format!("https://github.com/{GITHUB_REPO}/releases/tag/v{ver}")),
        version: ver,
        pub_date: rel.published_at,
        notes: rel.body.unwrap_or_default(),
        download_url: chosen.browser_download_url.clone(),
        expected_sha256: None,
        total_bytes: Some(chosen.size),
        is_installer,
    }))
}

/// Download the update artifact into `%LOCALAPPDATA%\Keystone\updates\` with streaming progress
/// and mandatory SHA-256 verification when provided in `latest.json`.
pub async fn download_update(
    info: &UpdateInfo,
    proxy_prefix: &str,
    progress_tx: async_channel::Sender<DownloadProgress>,
) {
    let res = download_update_inner(info, proxy_prefix, &progress_tx).await;
    match res {
        Ok((file_path, verified_sha256)) => {
            let _ = progress_tx
                .send(DownloadProgress::Done {
                    file_path,
                    verified_sha256,
                })
                .await;
        }
        Err(e) => {
            let _ = progress_tx
                .send(DownloadProgress::Failed(e.to_string()))
                .await;
        }
    }
}

async fn download_update_inner(
    info: &UpdateInfo,
    proxy_prefix: &str,
    progress_tx: &async_channel::Sender<DownloadProgress>,
) -> Result<(PathBuf, bool)> {
    let dir = updates_cache_dir();
    fs::create_dir_all(&dir).context("创建更新缓存目录失败")?;

    let filename = if info.is_installer {
        format!("Keystone_{}_x64-setup.exe", info.version)
    } else {
        format!("keystone_{}.exe", info.version)
    };
    let final_path = dir.join(&filename);
    let tmp_path = dir.join(format!("{filename}.part"));

    // Reuse cached file if it already matches expected SHA-256
    if final_path.is_file() {
        if let Some(expected) = &info.expected_sha256 {
            if let Ok(existing_hash) = sha256_file(&final_path) {
                if existing_hash.eq_ignore_ascii_case(expected.trim()) {
                    return Ok((final_path, true));
                }
            }
        }
    }

    let url = apply_proxy_prefix(&info.download_url, proxy_prefix);
    if !url.starts_with("https://") {
        bail!("仅允许通过 HTTPS 下载更新包");
    }

    let client = build_client(Duration::from_secs(300))?;
    let mut resp = client
        .get(&url)
        .send()
        .await
        .context("下载更新包连接失败")?;

    if !resp.status().is_success() {
        bail!("下载失败，服务器返回 HTTP {}", resp.status());
    }

    let total = resp.content_length().or(info.total_bytes);
    if let Some(sz) = total {
        if sz > MAX_INSTALLER_BYTES {
            bail!("更新包体积异常 ({sz} bytes)，已拒绝下载");
        }
    }

    let mut file = File::create(&tmp_path).context("创建临时下载文件失败")?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut last_reported: u64 = 0;

    while let Some(chunk) = resp.chunk().await.context("下载数据流中断")? {
        downloaded = downloaded.saturating_add(chunk.len() as u64);
        if downloaded > MAX_INSTALLER_BYTES {
            let _ = fs::remove_file(&tmp_path);
            bail!("下载内容超过安全上限，已中止");
        }
        file.write_all(&chunk).context("写入更新文件失败")?;
        hasher.update(&chunk);

        if downloaded.saturating_sub(last_reported) >= 128 * 1024 {
            last_reported = downloaded;
            let _ = progress_tx
                .send(DownloadProgress::Bytes { downloaded, total })
                .await;
        }
    }
    file.flush()?;
    drop(file);

    let actual_sha = hex::encode(hasher.finalize());
    let verified = if let Some(expected) = &info.expected_sha256 {
        let exp = expected.trim();
        if !actual_sha.eq_ignore_ascii_case(exp) {
            let _ = fs::remove_file(&tmp_path);
            bail!(
                "SHA-256 校验失败（文件可能损坏或被篡改）\n期望：{exp}\n实际：{actual_sha}"
            );
        }
        true
    } else {
        false
    };

    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&tmp_path, &final_path).context("重命名更新文件失败")?;

    let _ = progress_tx
        .send(DownloadProgress::Bytes {
            downloaded,
            total: Some(downloaded),
        })
        .await;

    Ok((final_path, verified))
}

fn sha256_file(path: &Path) -> Result<String> {
    let bytes = fs::read(path)?;
    let mut h = Sha256::new();
    h.update(&bytes);
    Ok(hex::encode(h.finalize()))
}

/// Launch the downloaded update and exit cleanly:
/// - Installer artifact: runs NSIS silent upgrade `/S /RELAUNCH /D=<install_dir>` (or interactive wizard if portable chose setup)
/// - Portable binary artifact: spawns a detached Windows swapper batch that waits for this PID, replaces `keystone.exe`, and relaunches with `--updated`
pub fn launch_update_and_prepare_exit(
    mode: &InstallMode,
    downloaded_file: &Path,
    is_installer: bool,
) -> Result<()> {
    if !downloaded_file.is_file() {
        bail!("更新文件不存在：{}", downloaded_file.display());
    }

    if is_installer {
        let mut cmd = std::process::Command::new(downloaded_file);
        if let InstallMode::Installed(install_dir) = mode {
            // Silent upgrade in-place + auto relaunch after NSIS completes!
            // Note: NSIS requires `/D=<path>` as the very last argument without quotes.
            cmd.arg("/S").arg("/RELAUNCH");
            cmd.arg(format!("/D={}", install_dir.display()));
        }
        cmd.spawn().context("启动 Keystone 安装程序失败")?;
        return Ok(());
    }

    // Portable in-place atomic self-swap via hidden detached PowerShell script
    let target_exe = match mode {
        InstallMode::Portable(exe) => exe.clone(),
        InstallMode::Installed(dir) => dir.join("keystone.exe"),
    };
    let pid = std::process::id();
    let script_path = updates_cache_dir().join("apply_portable_update.ps1");
    let src_escaped = downloaded_file.to_string_lossy().replace('\'', "''");
    let dst_escaped = target_exe.to_string_lossy().replace('\'', "''");

    let script = format!(
        r#"$ErrorActionPreference = 'SilentlyContinue'
$pidToWait = {pid}
for ($i = 0; $i -lt 60; $i++) {{
    if (-not (Get-Process -Id $pidToWait -ErrorAction SilentlyContinue)) {{ break }}
    Start-Sleep -Milliseconds 250
}}
Copy-Item -LiteralPath '{src_escaped}' -Destination '{dst_escaped}' -Force
Start-Process -FilePath '{dst_escaped}' -ArgumentList '--updated'
Remove-Item -LiteralPath '{src_escaped}' -Force
"#
    );
    fs::write(&script_path, script).context("写入便携版热替换脚本失败")?;

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-WindowStyle",
                "Hidden",
                "-ExecutionPolicy",
                "Bypass",
                "-File",
            ])
            .arg(&script_path)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .context("启动便携版更新替换进程失败")?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_v_prefix_and_prevents_downgrade() {
        assert!(is_newer_version("0.2.0", "0.3.0"));
        assert!(is_newer_version("v0.2.0", "v0.3.1"));
        assert!(!is_newer_version("0.3.0", "0.3.0"));
        assert!(!is_newer_version("0.3.0", "0.2.9"));
        assert!(!is_newer_version("0.3.0", "not-a-version"));
    }

    #[test]
    fn manifest_json_parses_cleanly() {
        let raw = r#"{
            "version": "0.4.0",
            "pub_date": "2026-12-23T10:00:00Z",
            "notes": "Bug fixes",
            "installer_url": "https://github.com/ALiingg/Keystone/releases/download/v0.4.0/Keystone_0.4.0_x64-setup.exe",
            "installer_sha256": "deadbeef",
            "installer_size": 12345678,
            "portable_url": "https://github.com/ALiingg/Keystone/releases/download/v0.4.0/keystone.exe",
            "portable_sha256": "cafebabe"
        }"#;
        let m: UpdateManifest = serde_json::from_str(raw).unwrap();
        assert_eq!(m.version, "0.4.0");
        assert_eq!(m.installer_sha256.as_deref(), Some("deadbeef"));
        assert_eq!(m.portable_sha256.as_deref(), Some("cafebabe"));
    }

    #[test]
    fn proxy_prefix_formats_cleanly() {
        assert_eq!(
            apply_proxy_prefix("https://github.com/a/b", ""),
            "https://github.com/a/b"
        );
        assert_eq!(
            apply_proxy_prefix("https://github.com/a/b", "https://gh-proxy.com/"),
            "https://gh-proxy.com/https://github.com/a/b"
        );
    }
}
