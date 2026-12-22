use std::time::Duration;

use anyhow::{Context, Result};
use keystone_vault::{ConnectionProfile, VaultStore};
use russh_sftp::client::SftpSession;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::client::connect_profile;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SftpEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub permissions: Option<u32>,
    pub modified: Option<u32>,
}

async fn open_sftp(
    vault: &VaultStore,
    profile: &ConnectionProfile,
    timeout: Duration,
) -> Result<(crate::client::SshConnection, SftpSession)> {
    let conn = connect_profile(vault, profile, timeout).await?;
    let channel = conn
        .handle
        .channel_open_session()
        .await
        .context("Failed to open SSH channel for SFTP")?;
    channel
        .request_subsystem(true, "sftp")
        .await
        .context("Remote host rejected SFTP subsystem")?;
    let sftp = SftpSession::new(channel.into_stream())
        .await
        .context("Failed to initialize SFTP session")?;
    Ok((conn, sftp))
}

pub async fn sftp_list_dir(
    vault: &VaultStore,
    profile: &ConnectionProfile,
    remote_dir: &str,
    timeout: Duration,
) -> Result<Vec<SftpEntry>> {
    let dir = if remote_dir.trim().is_empty() {
        "."
    } else {
        remote_dir.trim()
    };
    let (conn, sftp) = open_sftp(vault, profile, timeout).await?;
    let mut entries = Vec::new();
    let rd = tokio::time::timeout(timeout, sftp.read_dir(dir))
        .await
        .context("SFTP read_dir timed out")?
        .with_context(|| format!("SFTP read_dir failed for '{dir}'"))?;

    let prefix = dir.trim_end_matches('/');
    for entry in rd {
        let name = entry.file_name();
        let meta = entry.metadata();
        let is_dir = meta.is_dir();
        let size = meta.len();
        let path = if prefix == "." || prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        entries.push(SftpEntry {
            name,
            path,
            is_dir,
            size,
            permissions: meta.permissions,
            modified: meta.mtime,
        });
    }
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
    let _ = sftp.close().await;
    conn.disconnect().await;
    Ok(entries)
}

pub async fn sftp_read_text(
    vault: &VaultStore,
    profile: &ConnectionProfile,
    remote_path: &str,
    max_bytes: usize,
    timeout: Duration,
) -> Result<(String, bool)> {
    let (conn, sftp) = open_sftp(vault, profile, timeout).await?;
    let mut file = tokio::time::timeout(timeout, sftp.open(remote_path))
        .await
        .context("SFTP open timed out")?
        .with_context(|| format!("Failed to open remote file '{remote_path}'"))?;

    let mut buf = vec![0u8; max_bytes.saturating_add(1)];
    let mut total = 0usize;
    while total < buf.len() {
        let n = file.read(&mut buf[total..]).await?;
        if n == 0 {
            break;
        }
        total += n;
    }
    let truncated = total > max_bytes;
    let slice = &buf[..total.min(max_bytes)];
    let text = String::from_utf8_lossy(slice).to_string();

    let _ = sftp.close().await;
    conn.disconnect().await;
    Ok((text, truncated))
}

pub async fn sftp_write_bytes(
    vault: &VaultStore,
    profile: &ConnectionProfile,
    remote_path: &str,
    data: &[u8],
    timeout: Duration,
) -> Result<usize> {
    let (conn, sftp) = open_sftp(vault, profile, timeout).await?;
    let mut file = tokio::time::timeout(timeout, sftp.create(remote_path))
        .await
        .context("SFTP create timed out")?
        .with_context(|| format!("Failed to create remote file '{remote_path}'"))?;

    file.write_all(data).await?;
    file.flush().await?;
    file.shutdown().await?;

    let _ = sftp.close().await;
    conn.disconnect().await;
    Ok(data.len())
}
