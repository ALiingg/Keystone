use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use chrono::Utc;
use keystone_vault::{ConnectionKind, VaultStore};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, watch};
use uuid::Uuid;

use crate::client::connect_profile;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunnelInfo {
    pub id: String,
    pub ssh_alias: String,
    pub local_addr: String,
    pub local_port: u16,
    pub remote_host: String,
    pub remote_port: u16,
    pub active_conns: usize,
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub created_at: String,
    pub managed_for_db: Option<String>,
}

struct ActiveTunnel {
    info: TunnelInfo,
    active_conns: Arc<AtomicUsize>,
    bytes_in: Arc<AtomicU64>,
    bytes_out: Arc<AtomicU64>,
    shutdown_tx: watch::Sender<bool>,
}

#[derive(Clone, Default)]
pub struct TunnelManager {
    inner: Arc<Mutex<HashMap<String, ActiveTunnel>>>,
}

impl TunnelManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn list_tunnels(&self) -> Vec<TunnelInfo> {
        let guard = self.inner.lock().await;
        let mut out: Vec<TunnelInfo> = guard
            .values()
            .map(|t| {
                let mut info = t.info.clone();
                info.active_conns = t.active_conns.load(Ordering::Relaxed);
                info.bytes_in = t.bytes_in.load(Ordering::Relaxed);
                info.bytes_out = t.bytes_out.load(Ordering::Relaxed);
                info
            })
            .collect();
        out.sort_by(|a, b| a.created_at.cmp(&b.created_at));
        out
    }

    /// Ensure a local TCP forward exists for `(ssh_alias, remote_host, remote_port)`.
    /// Reuses an existing tunnel if one is already running.
    pub async fn ensure_tunnel(
        &self,
        vault: &VaultStore,
        ssh_alias: &str,
        remote_host: &str,
        remote_port: u16,
        local_port_opt: Option<u16>,
        managed_for_db: Option<String>,
        timeout: Duration,
    ) -> Result<TunnelInfo> {
        {
            let guard = self.inner.lock().await;
            for t in guard.values() {
                if t.info.ssh_alias == ssh_alias
                    && t.info.remote_host == remote_host
                    && t.info.remote_port == remote_port
                    && (local_port_opt.is_none() || local_port_opt == Some(t.info.local_port))
                {
                    let mut info = t.info.clone();
                    info.active_conns = t.active_conns.load(Ordering::Relaxed);
                    info.bytes_in = t.bytes_in.load(Ordering::Relaxed);
                    info.bytes_out = t.bytes_out.load(Ordering::Relaxed);
                    return Ok(info);
                }
            }
        }

        let ssh_profile = vault
            .get_by_alias(ssh_alias)?
            .ok_or_else(|| anyhow!("SSH tunnel host '{ssh_alias}' not found in vault"))?;
        if ssh_profile.kind != ConnectionKind::Ssh {
            bail!("Tunnel host '{ssh_alias}' is not an SSH profile");
        }

        let ssh_conn = Arc::new(connect_profile(vault, &ssh_profile, timeout).await?);
        let bind_port = local_port_opt.unwrap_or(0);
        let listener = TcpListener::bind(("127.0.0.1", bind_port))
            .await
            .with_context(|| format!("Failed to bind local tunnel port 127.0.0.1:{bind_port}"))?;
        let local_addr = listener.local_addr()?;
        let actual_port = local_addr.port();

        let id = Uuid::new_v4().to_string();
        let active_conns = Arc::new(AtomicUsize::new(0));
        let bytes_in = Arc::new(AtomicU64::new(0));
        let bytes_out = Arc::new(AtomicU64::new(0));
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

        let info = TunnelInfo {
            id: id.clone(),
            ssh_alias: ssh_alias.to_string(),
            local_addr: format!("127.0.0.1:{actual_port}"),
            local_port: actual_port,
            remote_host: remote_host.to_string(),
            remote_port,
            active_conns: 0,
            bytes_in: 0,
            bytes_out: 0,
            created_at: Utc::now().to_rfc3339(),
            managed_for_db,
        };

        let remote_h = remote_host.to_string();
        let ac_clone = active_conns.clone();
        let bi_clone = bytes_in.clone();
        let bo_clone = bytes_out.clone();
        let map_ref = self.inner.clone();
        let id_clone = id.clone();

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shutdown_rx.changed() => {
                        if *shutdown_rx.borrow() {
                            break;
                        }
                    }
                    accept_res = listener.accept() => {
                        let Ok((mut tcp_stream, peer)) = accept_res else {
                            break;
                        };
                        let conn_ref = ssh_conn.clone();
                        let rh = remote_h.clone();
                        let ac = ac_clone.clone();
                        let bi = bi_clone.clone();
                        let bo = bo_clone.clone();

                        tokio::spawn(async move {
                            ac.fetch_add(1, Ordering::Relaxed);
                            let open_res = conn_ref
                                .handle
                                .channel_open_direct_tcpip(
                                    &rh,
                                    remote_port as u32,
                                    "127.0.0.1",
                                    peer.port() as u32,
                                )
                                .await;
                            if let Ok(channel) = open_res {
                                let mut ssh_stream = channel.into_stream();
                                if let Ok((to_remote, from_remote)) =
                                    tokio::io::copy_bidirectional(&mut tcp_stream, &mut ssh_stream).await
                                {
                                    bo.fetch_add(to_remote, Ordering::Relaxed);
                                    bi.fetch_add(from_remote, Ordering::Relaxed);
                                }
                            }
                            ac.fetch_sub(1, Ordering::Relaxed);
                        });
                    }
                }
            }
            ssh_conn.disconnect().await;
            let mut guard = map_ref.lock().await;
            guard.remove(&id_clone);
        });

        let mut guard = self.inner.lock().await;
        guard.insert(
            id,
            ActiveTunnel {
                info: info.clone(),
                active_conns,
                bytes_in,
                bytes_out,
                shutdown_tx,
            },
        );
        Ok(info)
    }

    pub async fn stop_tunnel(&self, tunnel_id: &str) -> bool {
        let guard = self.inner.lock().await;
        if let Some(t) = guard.get(tunnel_id) {
            let _ = t.shutdown_tx.send(true);
            return true;
        }
        false
    }
}
