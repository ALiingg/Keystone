use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use chrono::Utc;
use keystone_policy::RiskLevel;
use keystone_vault::{EnvTag, default_data_dir};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, oneshot};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcDescriptor {
    pub port: u16,
    pub token: String,
    pub pid: u32,
}

pub fn ipc_descriptor_path() -> PathBuf {
    default_data_dir().join("ipc.json")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub id: String,
    pub source: String,
    pub tool: String,
    pub alias: String,
    pub env: EnvTag,
    pub endpoint: String,
    pub risk: RiskLevel,
    pub reason: String,
    pub payload_preview: String,
    pub created_at: String,
}

impl ApprovalRequest {
    pub fn new(
        source: impl Into<String>,
        tool: impl Into<String>,
        alias: impl Into<String>,
        env: EnvTag,
        endpoint: impl Into<String>,
        risk: RiskLevel,
        reason: impl Into<String>,
        payload_preview: impl Into<String>,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            source: source.into(),
            tool: tool.into(),
            alias: alias.into(),
            env,
            endpoint: endpoint.into(),
            risk,
            reason: reason.into(),
            payload_preview: payload_preview.into(),
            created_at: Utc::now().to_rfc3339(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum ApprovalOutcome {
    ApprovedOnce,
    ApprovedSession,
    Denied { reason: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum IpcMessage {
    Ping,
    RequestApproval { request: ApprovalRequest },
    AuditNotify,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct IpcEnvelope {
    token: String,
    msg: IpcMessage,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum IpcReply {
    Pong,
    Ack,
    ApprovalResult { outcome: ApprovalOutcome },
    Error { message: String },
}

struct PendingEntry {
    request: ApprovalRequest,
    responder: oneshot::Sender<ApprovalOutcome>,
}

#[derive(Clone, Default)]
pub struct ApprovalBroker {
    pending: Arc<Mutex<Vec<PendingEntry>>>,
    /// Temporary 5-minute session grants keyed by `(alias, tool, risk)`.
    session_grants: Arc<Mutex<HashMap<(String, String, String), Instant>>>,
    notify_tx: Arc<Mutex<Option<tokio::sync::mpsc::UnboundedSender<IpcUiSignal>>>>,
}

#[derive(Debug, Clone)]
pub enum IpcUiSignal {
    ApprovalQueued(ApprovalRequest),
    AuditUpdated,
}

impl ApprovalBroker {
    pub fn new() -> (Self, tokio::sync::mpsc::UnboundedReceiver<IpcUiSignal>) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let broker = Self {
            pending: Arc::new(Mutex::new(Vec::new())),
            session_grants: Arc::new(Mutex::new(HashMap::new())),
            notify_tx: Arc::new(Mutex::new(Some(tx))),
        };
        (broker, rx)
    }

    pub async fn list_pending(&self) -> Vec<ApprovalRequest> {
        let guard = self.pending.lock().await;
        guard.iter().map(|e| e.request.clone()).collect()
    }

    pub async fn resolve(&self, request_id: &str, outcome: ApprovalOutcome) -> bool {
        let mut guard = self.pending.lock().await;
        let Some(pos) = guard.iter().position(|e| e.request.id == request_id) else {
            return false;
        };
        let entry = guard.remove(pos);
        drop(guard);

        if matches!(outcome, ApprovalOutcome::ApprovedSession) {
            let key = (
                entry.request.alias.clone(),
                entry.request.tool.clone(),
                entry.request.risk.as_str().to_string(),
            );
            let mut grants = self.session_grants.lock().await;
            grants.insert(key, Instant::now() + Duration::from_secs(300));
        }
        let _ = entry.responder.send(outcome);
        true
    }

    async fn enqueue_and_wait(&self, req: ApprovalRequest) -> ApprovalOutcome {
        // HighRisk operations always require fresh approval (never cached by session grant)
        if req.risk != RiskLevel::HighRisk {
            let key = (
                req.alias.clone(),
                req.tool.clone(),
                req.risk.as_str().to_string(),
            );
            let mut grants = self.session_grants.lock().await;
            if let Some(&exp) = grants.get(&key) {
                if Instant::now() < exp {
                    return ApprovalOutcome::ApprovedSession;
                } else {
                    grants.remove(&key);
                }
            }
        }

        let (tx, rx) = oneshot::channel();
        let req_id = req.id.clone();
        {
            let mut guard = self.pending.lock().await;
            guard.push(PendingEntry {
                request: req.clone(),
                responder: tx,
            });
        }
        if let Some(sig) = self.notify_tx.lock().await.as_ref() {
            let _ = sig.send(IpcUiSignal::ApprovalQueued(req));
        }

        match tokio::time::timeout(Duration::from_secs(120), rx).await {
            Ok(Ok(outcome)) => outcome,
            _ => {
                let mut guard = self.pending.lock().await;
                guard.retain(|e| e.request.id != req_id);
                ApprovalOutcome::Denied {
                    reason: "GUI 审批超时（120s 未操作），已自动拒绝".into(),
                }
            }
        }
    }

    async fn notify_audit(&self) {
        if let Some(sig) = self.notify_tx.lock().await.as_ref() {
            let _ = sig.send(IpcUiSignal::AuditUpdated);
        }
    }
}

pub async fn start_ipc_server(broker: ApprovalBroker) -> Result<IpcDescriptor> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .context("Failed to bind Keystone local IPC listener")?;
    let port = listener.local_addr()?.port();
    let mut raw_token = [0u8; 24];
    rand::rngs::OsRng.fill_bytes(&mut raw_token);
    let token: String = raw_token.iter().map(|b| format!("{b:02x}")).collect();

    let desc = IpcDescriptor {
        port,
        token: token.clone(),
        pid: std::process::id(),
    };
    let path = ipc_descriptor_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&path, serde_json::to_string_pretty(&desc)?)?;

    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let b = broker.clone();
            let expected_token = token.clone();
            tokio::spawn(async move {
                let _ = handle_client(stream, b, &expected_token).await;
            });
        }
    });

    Ok(desc)
}

async fn handle_client(
    stream: TcpStream,
    broker: ApprovalBroker,
    expected_token: &str,
) -> Result<()> {
    let (reader, mut writer) = stream.into_split();
    let mut buf_reader = BufReader::new(reader);
    let mut line = String::new();
    let n = buf_reader.read_line(&mut line).await?;
    if n == 0 {
        return Ok(());
    }

    let reply = match serde_json::from_str::<IpcEnvelope>(line.trim()) {
        Ok(env) if env.token == expected_token => match env.msg {
            IpcMessage::Ping => IpcReply::Pong,
            IpcMessage::AuditNotify => {
                broker.notify_audit().await;
                IpcReply::Ack
            }
            IpcMessage::RequestApproval { request } => {
                let outcome = broker.enqueue_and_wait(request).await;
                IpcReply::ApprovalResult { outcome }
            }
        },
        Ok(_) => IpcReply::Error {
            message: "Invalid IPC token".into(),
        },
        Err(e) => IpcReply::Error {
            message: format!("Malformed IPC request: {e}"),
        },
    };

    let mut out = serde_json::to_string(&reply)?;
    out.push('\n');
    writer.write_all(out.as_bytes()).await?;
    writer.flush().await?;
    Ok(())
}

fn read_descriptor() -> Option<IpcDescriptor> {
    let data = std::fs::read_to_string(ipc_descriptor_path()).ok()?;
    serde_json::from_str(&data).ok()
}

async fn send_ipc(desc: &IpcDescriptor, msg: IpcMessage, timeout: Duration) -> Result<IpcReply> {
    let stream = tokio::time::timeout(
        Duration::from_secs(2),
        TcpStream::connect(("127.0.0.1", desc.port)),
    )
    .await
    .context("IPC connect timed out")??;

    let (reader, mut writer) = stream.into_split();
    let env = IpcEnvelope {
        token: desc.token.clone(),
        msg,
    };
    let mut line = serde_json::to_string(&env)?;
    line.push('\n');
    writer.write_all(line.as_bytes()).await?;
    writer.flush().await?;

    let mut buf_reader = BufReader::new(reader);
    let mut resp_line = String::new();
    tokio::time::timeout(timeout, buf_reader.read_line(&mut resp_line))
        .await
        .context("IPC reply timed out")??;
    let reply: IpcReply = serde_json::from_str(resp_line.trim())?;
    Ok(reply)
}

pub async fn request_gui_approval(
    request: ApprovalRequest,
    auto_launch_gui: bool,
) -> ApprovalOutcome {
    let mut desc = match read_descriptor() {
        Some(d) => match send_ipc(&d, IpcMessage::Ping, Duration::from_secs(2)).await {
            Ok(IpcReply::Pong) => Some(d),
            _ => None,
        },
        None => None,
    };

    if desc.is_none() && auto_launch_gui {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe)
                .arg("--focus-approvals")
                .spawn();
            for _ in 0..20 {
                tokio::time::sleep(Duration::from_millis(250)).await;
                if let Some(d) = read_descriptor() {
                    if matches!(
                        send_ipc(&d, IpcMessage::Ping, Duration::from_secs(1)).await,
                        Ok(IpcReply::Pong)
                    ) {
                        desc = Some(d);
                        break;
                    }
                }
            }
        }
    }

    let Some(d) = desc else {
        return ApprovalOutcome::Denied {
            reason: "Keystone 桌面端未运行，无法弹出审批窗口，已按安全策略拒绝此次操作。请先启动 Keystone。".into(),
        };
    };

    match send_ipc(
        &d,
        IpcMessage::RequestApproval { request },
        Duration::from_secs(130),
    )
    .await
    {
        Ok(IpcReply::ApprovalResult { outcome }) => outcome,
        Ok(IpcReply::Error { message }) => ApprovalOutcome::Denied { reason: message },
        _ => ApprovalOutcome::Denied {
            reason: "与 Keystone 桌面端审批通道通信失败，已拒绝".into(),
        },
    }
}

pub async fn notify_gui_audit() {
    if let Some(d) = read_descriptor() {
        let _ = send_ipc(&d, IpcMessage::AuditNotify, Duration::from_secs(1)).await;
    }
}
