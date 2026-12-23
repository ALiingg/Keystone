use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use keystone_vault::{
    ConnectionKind, ConnectionProfile, ResolvedSecrets, SshAuthKind, SshExecMode, VaultStore,
};
use russh::client::{self, Handle};
use russh_keys::PublicKey;
use russh::{ChannelMsg, Disconnect};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub struct ClientHandler;

#[async_trait::async_trait]
impl client::Handler for ClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        _server_public_key: &PublicKey,
    ) -> std::result::Result<bool, Self::Error> {
        Ok(true)
    }
}

pub struct SshConnection {
    pub handle: Handle<ClientHandler>,
    pub profile: ConnectionProfile,
    /// Keep jump-host handles alive so forwarded channels stay open.
    _jump_handles: Vec<Handle<ClientHandler>>,
}

impl SshConnection {
    pub async fn disconnect(&self) {
        let _ = self
            .handle
            .disconnect(Disconnect::ByApplication, "closed", "en")
            .await;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: Option<u32>,
    pub mode_used: String,
    pub elapsed_ms: u64,
    pub truncated: bool,
}

pub fn connect_profile<'a>(
    vault: &'a VaultStore,
    profile: &'a ConnectionProfile,
    timeout: Duration,
) -> Pin<Box<dyn Future<Output = Result<SshConnection>> + Send + 'a>> {
    connect_profile_with_password(vault, profile, None, timeout)
}

pub fn connect_profile_with_password<'a>(
    vault: &'a VaultStore,
    profile: &'a ConnectionProfile,
    password_override: Option<String>,
    timeout: Duration,
) -> Pin<Box<dyn Future<Output = Result<SshConnection>> + Send + 'a>> {
    Box::pin(async move {
        let mut visited = HashSet::new();
        connect_recursive(vault, profile, password_override, timeout, &mut visited).await
    })
}

fn connect_recursive<'a>(
    vault: &'a VaultStore,
    profile: &'a ConnectionProfile,
    password_override: Option<String>,
    timeout: Duration,
    visited: &'a mut HashSet<String>,
) -> Pin<Box<dyn Future<Output = Result<SshConnection>> + Send + 'a>> {
    Box::pin(async move {
        if !visited.insert(profile.alias.clone()) {
            bail!("Detected circular SSH JumpHost chain involving '{}'", profile.alias);
        }

        let mut secrets = vault.get_secrets(&profile.id)?;
        if let Some(pw) = password_override {
            secrets.password = Some(pw);
        }
        let mut cfg = client::Config::default();
        cfg.inactivity_timeout = Some(Duration::from_secs(300));
        cfg.keepalive_interval = Some(Duration::from_secs(20));
        let cfg = Arc::new(cfg);

        let port = if profile.port == 0 { 22 } else { profile.port };
        let mut jump_handles = Vec::new();

        let mut handle = if let Some(jump_alias) = profile
            .jump_host_alias
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            let jump_profile = vault
                .get_by_alias(jump_alias)?
                .ok_or_else(|| anyhow!("JumpHost alias '{}' not found in vault", jump_alias))?;
            if jump_profile.kind != ConnectionKind::Ssh {
                bail!("JumpHost '{}' is not an SSH connection", jump_alias);
            }
            let jump_conn = connect_recursive(vault, &jump_profile, None, timeout, visited).await?;
            let channel = tokio::time::timeout(
                timeout,
                jump_conn
                    .handle
                    .channel_open_direct_tcpip(&profile.host, port as u32, "127.0.0.1", 0),
            )
            .await
            .context("Timed out opening JumpHost tunnel channel")?
            .context("JumpHost rejected direct-tcpip channel")?;

            let stream = channel.into_stream();
            let h = tokio::time::timeout(
                timeout,
                client::connect_stream(cfg, stream, ClientHandler),
            )
            .await
            .context("Timed out connecting to target SSH through JumpHost")?
            .context("SSH handshake through JumpHost failed")?;

            jump_handles.extend(jump_conn._jump_handles);
            jump_handles.push(jump_conn.handle);
            h
        } else {
            let addr = format!("{}:{}", profile.host, port);
            tokio::time::timeout(timeout, client::connect(cfg, &addr, ClientHandler))
                .await
                .with_context(|| format!("Timed out connecting to SSH {addr}"))?
                .with_context(|| format!("Failed to establish SSH connection to {addr}"))?
        };

        authenticate(&mut handle, profile, &secrets).await?;

        Ok(SshConnection {
            handle,
            profile: profile.clone(),
            _jump_handles: jump_handles,
        })
    })
}

async fn authenticate(
    handle: &mut Handle<ClientHandler>,
    profile: &ConnectionProfile,
    secrets: &ResolvedSecrets,
) -> Result<()> {
    let user = if profile.username.trim().is_empty() {
        "root"
    } else {
        profile.username.trim()
    };

    match profile.ssh_auth_kind {
        SshAuthKind::PrivateKeyFile => {
            let key_path = profile
                .ssh_key_path
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| anyhow!("SSH private key path is not configured for '{}'", profile.alias))?;
            let key = russh_keys::load_secret_key(key_path, secrets.passphrase.as_deref())
                .with_context(|| format!("Failed to load SSH private key from {key_path}"))?;
            let ok = auth_with_key(handle, user, key).await?;
            if !ok {
                bail!("SSH public-key authentication rejected by server for user '{user}'");
            }
        }
        SshAuthKind::PrivateKeyInline => {
            let pem = secrets
                .inline_private_key
                .as_deref()
                .ok_or_else(|| anyhow!("Inline private key is missing in vault for '{}'", profile.alias))?;
            let key = russh_keys::decode_secret_key(pem, secrets.passphrase.as_deref())
                .context("Failed to decode inline SSH private key")?;
            let ok = auth_with_key(handle, user, key).await?;
            if !ok {
                bail!("SSH inline-key authentication rejected by server for user '{user}'");
            }
        }
        SshAuthKind::Password => {
            let pw = secrets.password.as_deref().unwrap_or("");
            let ok = handle
                .authenticate_password(user, pw)
                .await
                .context("SSH password auth transport error")?;
            if !ok {
                // Fallback to keyboard-interactive (common on bastion gateways / PAM SSH)
                let kb_ok = auth_keyboard_interactive(handle, user, pw).await?;
                if !kb_ok {
                    bail!("SSH password / keyboard-interactive authentication failed for user '{user}'");
                }
            }
        }
    }
    Ok(())
}

async fn auth_with_key(
    handle: &mut Handle<ClientHandler>,
    user: &str,
    key: russh_keys::PrivateKey,
) -> Result<bool> {
    let key_with_alg = russh_keys::key::PrivateKeyWithHashAlg::new(Arc::new(key), None)?;
    let res = handle
        .authenticate_publickey(user, key_with_alg)
        .await
        .context("SSH publickey authentication error")?;
    Ok(res)
}

async fn auth_keyboard_interactive(
    handle: &mut Handle<ClientHandler>,
    user: &str,
    password: &str,
) -> Result<bool> {
    use russh::client::KeyboardInteractiveAuthResponse;

    let mut resp = handle
        .authenticate_keyboard_interactive_start(user, None)
        .await
        .context("SSH keyboard-interactive start failed")?;

    for _ in 0..4 {
        match resp {
            KeyboardInteractiveAuthResponse::Success => return Ok(true),
            KeyboardInteractiveAuthResponse::Failure => return Ok(false),
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                let answers: Vec<String> = prompts.iter().map(|_| password.to_string()).collect();
                resp = handle
                    .authenticate_keyboard_interactive_respond(answers)
                    .await
                    .context("SSH keyboard-interactive respond failed")?;
            }
        }
    }
    Ok(false)
}

pub async fn test_ssh_connection(
    vault: &VaultStore,
    profile: &ConnectionProfile,
    timeout: Duration,
) -> Result<u64> {
    let start = Instant::now();
    let conn = connect_profile(vault, profile, timeout).await?;
    conn.disconnect().await;
    Ok(start.elapsed().as_millis() as u64)
}

pub async fn exec_command(
    vault: &VaultStore,
    profile: &ConnectionProfile,
    command: &str,
    timeout: Duration,
    max_output_bytes: usize,
) -> Result<ExecOutput> {
    let start = Instant::now();
    let conn = connect_profile(vault, profile, timeout).await?;

    let result = match profile.ssh_exec_mode {
        SshExecMode::Exec => {
            exec_via_channel(&conn.handle, command, timeout, max_output_bytes, start).await
        }
        SshExecMode::PtyShell => {
            exec_via_pty_shell(&conn.handle, command, timeout, max_output_bytes, start).await
        }
        SshExecMode::Auto => {
            match exec_via_channel(&conn.handle, command, timeout, max_output_bytes, start).await {
                Ok(out) => Ok(out),
                Err(_) => {
                    exec_via_pty_shell(&conn.handle, command, timeout, max_output_bytes, start).await
                }
            }
        }
    };

    conn.disconnect().await;
    result
}

async fn exec_via_channel(
    handle: &Handle<ClientHandler>,
    command: &str,
    timeout: Duration,
    max_output_bytes: usize,
    start: Instant,
) -> Result<ExecOutput> {
    let mut channel = handle
        .channel_open_session()
        .await
        .context("Failed to open SSH session channel")?;
    channel
        .exec(true, command)
        .await
        .context("SSH exec request rejected")?;

    let mut stdout_buf = Vec::new();
    let mut stderr_buf = Vec::new();
    let mut exit_code = None;
    let mut truncated = false;

    let read_fut = async {
        while let Some(msg) = channel.wait().await {
            match msg {
                ChannelMsg::Data { data } => {
                    if stdout_buf.len() < max_output_bytes {
                        let remain = max_output_bytes - stdout_buf.len();
                        let take = data.len().min(remain);
                        stdout_buf.extend_from_slice(&data[..take]);
                        if take < data.len() {
                            truncated = true;
                        }
                    } else {
                        truncated = true;
                    }
                }
                ChannelMsg::ExtendedData { data, ext: 1 } => {
                    if stderr_buf.len() < max_output_bytes {
                        let remain = max_output_bytes - stderr_buf.len();
                        let take = data.len().min(remain);
                        stderr_buf.extend_from_slice(&data[..take]);
                        if take < data.len() {
                            truncated = true;
                        }
                    } else {
                        truncated = true;
                    }
                }
                ChannelMsg::ExitStatus { exit_status } => {
                    exit_code = Some(exit_status);
                }
                ChannelMsg::Eof | ChannelMsg::Close => break,
                _ => {}
            }
        }
    };

    tokio::time::timeout(timeout, read_fut)
        .await
        .context("SSH exec timed out")?;

    Ok(ExecOutput {
        stdout: String::from_utf8_lossy(&stdout_buf).to_string(),
        stderr: String::from_utf8_lossy(&stderr_buf).to_string(),
        exit_code,
        mode_used: "exec".to_string(),
        elapsed_ms: start.elapsed().as_millis() as u64,
        truncated,
    })
}

/// PTY-backed execution for managed bastion hosts that ignore standard SSH `exec`.
async fn exec_via_pty_shell(
    handle: &Handle<ClientHandler>,
    command: &str,
    timeout: Duration,
    max_output_bytes: usize,
    start: Instant,
) -> Result<ExecOutput> {
    let mut channel = handle
        .channel_open_session()
        .await
        .context("Failed to open SSH PTY session channel")?;
    channel
        .request_pty(true, "xterm-256color", 160, 48, 0, 0, &[])
        .await
        .context("SSH request_pty failed")?;
    channel
        .request_shell(true)
        .await
        .context("SSH request_shell failed")?;

    let token = Uuid::new_v4().simple().to_string();
    let start_marker = format!("__KS_BEGIN_{token}__");
    let end_marker = format!("__KS_END_{token}__:");
    let wrapped = format!(
        "stty -echo 2>/dev/null; printf '\\n{start_marker}\\n'; {command}; printf '\\n{end_marker}%d\\n' $?; exit\n"
    );

    // Give bastion banner a brief moment before sending wrapped command
    tokio::time::sleep(Duration::from_millis(250)).await;
    channel.data(wrapped.as_bytes()).await?;

    let mut raw = Vec::new();
    let mut truncated = false;
    let mut exit_code = None;

    let read_fut = async {
        while let Some(msg) = channel.wait().await {
            match msg {
                ChannelMsg::Data { data } => {
                    if raw.len() < max_output_bytes.saturating_mul(2) {
                        raw.extend_from_slice(&data);
                    } else {
                        truncated = true;
                    }
                    let text = String::from_utf8_lossy(&raw);
                    if let Some(pos) = text.find(&end_marker) {
                        let tail = &text[pos + end_marker.len()..];
                        if let Some(nl) = tail.find('\n') {
                            let code_str = tail[..nl].trim();
                            exit_code = code_str.parse::<u32>().ok();
                            break;
                        }
                    }
                }
                ChannelMsg::Eof | ChannelMsg::Close => break,
                _ => {}
            }
        }
    };

    let _ = tokio::time::timeout(timeout, read_fut).await;

    let full_text = String::from_utf8_lossy(&raw);
    let body = if let Some(s_pos) = full_text.find(&start_marker) {
        let after = &full_text[s_pos + start_marker.len()..];
        let trimmed_start = after.trim_start_matches(['\r', '\n']);
        if let Some(e_pos) = trimmed_start.find(&end_marker) {
            trimmed_start[..e_pos].trim_end_matches(['\r', '\n']).to_string()
        } else {
            trimmed_start.to_string()
        }
    } else {
        full_text.to_string()
    };

    let mut final_stdout = body;
    if final_stdout.len() > max_output_bytes {
        final_stdout.truncate(max_output_bytes);
        truncated = true;
    }

    Ok(ExecOutput {
        stdout: final_stdout,
        stderr: String::new(),
        exit_code,
        mode_used: "pty_shell".to_string(),
        elapsed_ms: start.elapsed().as_millis() as u64,
        truncated,
    })
}
