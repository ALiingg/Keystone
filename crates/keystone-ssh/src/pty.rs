use std::time::Duration;

use anyhow::{Context, Result};
use keystone_vault::{ConnectionProfile, VaultStore};
use russh::ChannelMsg;
use tokio::sync::mpsc;

use crate::client::connect_profile_with_password;

#[derive(Debug, Clone)]
pub enum PtyEvent {
    Data(Vec<u8>),
    Closed(String),
}

enum PtyCmd {
    Input(Vec<u8>),
    Resize(u32, u32),
    Close,
}

#[derive(Clone)]
pub struct InteractiveSshSession {
    cmd_tx: mpsc::UnboundedSender<PtyCmd>,
}

impl InteractiveSshSession {
    pub async fn spawn(
        vault: &VaultStore,
        profile: &ConnectionProfile,
        password_override: Option<String>,
        cols: u32,
        rows: u32,
        timeout: Duration,
    ) -> Result<(Self, mpsc::UnboundedReceiver<PtyEvent>)> {
        let conn = connect_profile_with_password(vault, profile, password_override, timeout).await?;
        let mut channel = conn
            .handle
            .channel_open_session()
            .await
            .context("Failed to open SSH session channel for terminal")?;
        channel
            .request_pty(true, "xterm-256color", cols, rows, 0, 0, &[])
            .await
            .context("SSH request_pty failed")?;
        channel
            .request_shell(true)
            .await
            .context("SSH request_shell failed")?;

        let (cmd_tx, mut cmd_rx) = mpsc::unbounded_channel::<PtyCmd>();
        let (evt_tx, evt_rx) = mpsc::unbounded_channel::<PtyEvent>();

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    Some(cmd) = cmd_rx.recv() => {
                        match cmd {
                            PtyCmd::Input(bytes) => {
                                if channel.data(&bytes[..]).await.is_err() {
                                    let _ = evt_tx.send(PtyEvent::Closed("Write error".into()));
                                    break;
                                }
                            }
                            PtyCmd::Resize(c, r) => {
                                let _ = channel.window_change(c, r, 0, 0).await;
                            }
                            PtyCmd::Close => {
                                let _ = channel.eof().await;
                                let _ = evt_tx.send(PtyEvent::Closed("Closed by user".into()));
                                break;
                            }
                        }
                    }
                    msg = channel.wait() => {
                        match msg {
                            Some(ChannelMsg::Data { data }) => {
                                let _ = evt_tx.send(PtyEvent::Data(data.to_vec()));
                            }
                            Some(ChannelMsg::ExtendedData { data, .. }) => {
                                let _ = evt_tx.send(PtyEvent::Data(data.to_vec()));
                            }
                            Some(ChannelMsg::Eof | ChannelMsg::Close) | None => {
                                let _ = evt_tx.send(PtyEvent::Closed("Remote session closed".into()));
                                break;
                            }
                            _ => {}
                        }
                    }
                }
            }
            conn.disconnect().await;
        });

        Ok((Self { cmd_tx }, evt_rx))
    }

    pub fn send_bytes(&self, bytes: impl Into<Vec<u8>>) {
        let _ = self.cmd_tx.send(PtyCmd::Input(bytes.into()));
    }

    pub fn send_text(&self, text: &str) {
        self.send_bytes(text.as_bytes().to_vec());
    }

    pub fn resize(&self, cols: u32, rows: u32) {
        let _ = self.cmd_tx.send(PtyCmd::Resize(cols, rows));
    }

    pub fn close(&self) {
        let _ = self.cmd_tx.send(PtyCmd::Close);
    }
}
