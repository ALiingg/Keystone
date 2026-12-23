use std::io::{self, BufRead, Write};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use keystone_db::{QueryOptions, execute_query, execute_redis_command, list_databases, list_tables, describe_table, test_db_connection};
use keystone_ipc::{ApprovalOutcome, ApprovalRequest, notify_gui_audit, request_gui_approval};
use keystone_policy::{
    Classification, PolicyVerdict, RiskLevel, classify_redis, classify_shell, classify_sql,
    evaluate_policy, redact_secrets,
};
use keystone_ssh::{
    TunnelManager, exec_command, sftp_list_dir, sftp_read_text, sftp_write_bytes,
    test_ssh_connection,
};
use keystone_vault::{
    ConnectionKind, ConnectionProfile, NewAuditRecord, VaultStore,
};
use serde_json::{Value, json};

const PROTOCOL_VERSION: &str = "2024-11-05";

pub struct McpServer {
    vault: VaultStore,
    tunnels: TunnelManager,
}

impl McpServer {
    pub fn new(vault: VaultStore) -> Self {
        Self {
            vault,
            tunnels: TunnelManager::new(),
        }
    }

    pub fn run_stdio(self) -> Result<()> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;

        let stdin = io::stdin();
        let stdout = io::stdout();
        let mut out = io::BufWriter::new(stdout.lock());

        for line_res in stdin.lock().lines() {
            let Ok(line) = line_res else {
                break;
            };
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(req) = serde_json::from_str::<Value>(trimmed) else {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": "Parse error" }
                });
                let _ = write_json_line(&mut out, &err_resp);
                continue;
            };

            let resp_opt = rt.block_on(self.handle_jsonrpc_value(&req));
            if let Some(resp) = resp_opt {
                if write_json_line(&mut out, &resp).is_err() {
                    break;
                }
            }
        }
        Ok(())
    }

    pub async fn handle_jsonrpc_value(&self, req: &Value) -> Option<Value> {
        let id = req.get("id").cloned();
        let method = req
            .get("method")
            .and_then(|m| m.as_str())
            .unwrap_or_default();
        let params = req.get("params").cloned().unwrap_or(Value::Null);

        if id.is_none() || method.starts_with("notifications/") {
            return None;
        }
        let req_id = id.unwrap_or(Value::Null);

        let resp = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {
                        "tools": { "listChanged": false }
                    },
                    "serverInfo": {
                        "name": "keystone-mcp",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            }),
            "ping" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {}
            }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": { "tools": tool_definitions() }
            }),
            "tools/call" => {
                let name = params
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));

                match self.dispatch_tool(name, &args).await {
                    Ok(payload) => json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "content": [{ "type": "text", "text": payload }],
                            "isError": false
                        }
                    }),
                    Err(e) => json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "content": [{ "type": "text", "text": e.to_string() }],
                            "isError": true
                        }
                    }),
                }
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "error": { "code": -32601, "message": format!("Method not found: {method}") }
            }),
        };
        Some(resp)
    }

    async fn dispatch_tool(&self, name: &str, args: &Value) -> Result<String> {
        match name {
            "list_connections" => self.tool_list_connections(args),
            "test_connection" => self.tool_test_connection(args).await,
            "db_list_databases" => self.tool_db_list_databases(args).await,
            "db_list_tables" => self.tool_db_list_tables(args).await,
            "db_describe_table" => self.tool_db_describe_table(args).await,
            "db_query" => self.tool_db_query(args).await,
            "redis_command" => self.tool_redis_command(args).await,
            "ssh_exec" => self.tool_ssh_exec(args).await,
            "sftp_list" => self.tool_sftp_list(args).await,
            "sftp_read" => self.tool_sftp_read(args).await,
            "sftp_write" => self.tool_sftp_write(args).await,
            "audit_recent" => self.tool_audit_recent(args),
            _ => bail!("Unknown MCP tool: {name}"),
        }
    }

    fn require_profile(&self, args: &Value) -> Result<ConnectionProfile> {
        let alias = args
            .get("alias")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("Missing required parameter: alias"))?;
        self.vault
            .get_by_alias(alias)?
            .ok_or_else(|| anyhow!("Connection alias '{alias}' not found in Keystone vault"))
    }

    async fn enforce_policy(
        &self,
        profile: &ConnectionProfile,
        tool: &str,
        classification: &Classification,
        preview: &str,
    ) -> Result<String> {
        let settings = self.vault.get_settings().unwrap_or_default();
        match evaluate_policy(profile.mcp_policy, classification) {
            PolicyVerdict::Allow => Ok("Allowed".to_string()),
            PolicyVerdict::Deny { reason } => {
                let _ = self.vault.record_audit(&NewAuditRecord {
                    source: "mcp".into(),
                    tool: tool.into(),
                    alias: profile.alias.clone(),
                    action_summary: truncate_summary(preview, 500),
                    risk_level: classification.risk.as_str().into(),
                    decision: "Blocked".into(),
                    elapsed_ms: 0,
                    rows_or_bytes: None,
                    error_message: Some(reason.clone()),
                });
                notify_gui_audit().await;
                bail!("{reason}");
            }
            PolicyVerdict::RequireApproval { risk, reason } => {
                let req = ApprovalRequest::new(
                    "mcp",
                    tool,
                    profile.alias.clone(),
                    profile.env,
                    profile.endpoint_display(),
                    risk,
                    reason,
                    truncate_summary(preview, 2000),
                );
                match request_gui_approval(req, settings.auto_launch_approval_ui).await {
                    ApprovalOutcome::ApprovedOnce => Ok("ApprovedOnce".to_string()),
                    ApprovalOutcome::ApprovedSession => Ok("ApprovedSession".to_string()),
                    ApprovalOutcome::Denied { reason } => {
                        let _ = self.vault.record_audit(&NewAuditRecord {
                            source: "mcp".into(),
                            tool: tool.into(),
                            alias: profile.alias.clone(),
                            action_summary: truncate_summary(preview, 500),
                            risk_level: classification.risk.as_str().into(),
                            decision: "Denied".into(),
                            elapsed_ms: 0,
                            rows_or_bytes: None,
                            error_message: Some(reason.clone()),
                        });
                        notify_gui_audit().await;
                        bail!("审批未通过：{reason}");
                    }
                }
            }
        }
    }

    fn redact_for_profile(&self, profile: &ConnectionProfile, text: &str) -> String {
        let secrets = self.vault.get_secrets(&profile.id).unwrap_or_default();
        let vals = secrets.non_empty_values();
        redact_secrets(text, &vals)
    }

    fn tool_list_connections(&self, args: &Value) -> Result<String> {
        let kind_filter = args.get("kind").and_then(|v| v.as_str());
        let env_filter = args.get("env").and_then(|v| v.as_str());
        let include_disabled = args
            .get("include_disabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let all = self.vault.list_connections()?;
        let items: Vec<Value> = all
            .into_iter()
            .filter(|c| include_disabled || c.mcp_policy != keystone_vault::McpPolicy::Disabled)
            .filter(|c| {
                kind_filter
                    .map(|k| c.kind.as_str().eq_ignore_ascii_case(k))
                    .unwrap_or(true)
            })
            .filter(|c| {
                env_filter
                    .map(|e| c.env.as_str().eq_ignore_ascii_case(e))
                    .unwrap_or(true)
            })
            .map(|c| c.safe_mcp_summary())
            .collect();

        Ok(serde_json::to_string_pretty(&json!({
            "count": items.len(),
            "connections": items,
        }))?)
    }

    async fn tool_test_connection(&self, args: &Value) -> Result<String> {
        let profile = self.require_profile(args)?;
        let cls = Classification {
            risk: RiskLevel::ReadOnly,
            reason: "连接测活".into(),
        };
        let decision = self
            .enforce_policy(&profile, "test_connection", &cls, "ping/connect")
            .await?;

        let settings = self.vault.get_settings().unwrap_or_default();
        let timeout = Duration::from_secs(settings.query_timeout_secs.min(15));
        let start = Instant::now();
        let res = match profile.kind {
            ConnectionKind::Ssh => test_ssh_connection(&self.vault, &profile, timeout).await,
            _ => test_db_connection(&self.vault, &self.tunnels, &profile, timeout).await,
        };
        let elapsed = start.elapsed().as_millis() as u64;
        match res {
            Ok(ms) => {
                let _ = self.vault.update_latency(&profile.id, Some(ms));
                let _ = self.vault.record_audit(&NewAuditRecord {
                    source: "mcp".into(),
                    tool: "test_connection".into(),
                    alias: profile.alias.clone(),
                    action_summary: "test_connection".into(),
                    risk_level: "read_only".into(),
                    decision,
                    elapsed_ms: ms,
                    rows_or_bytes: None,
                    error_message: None,
                });
                notify_gui_audit().await;
                Ok(serde_json::to_string_pretty(&json!({
                    "alias": profile.alias,
                    "ok": true,
                    "latency_ms": ms
                }))?)
            }
            Err(e) => {
                let msg = self.redact_for_profile(&profile, &e.to_string());
                let _ = self.vault.record_audit(&NewAuditRecord {
                    source: "mcp".into(),
                    tool: "test_connection".into(),
                    alias: profile.alias.clone(),
                    action_summary: "test_connection".into(),
                    risk_level: "read_only".into(),
                    decision,
                    elapsed_ms: elapsed,
                    rows_or_bytes: None,
                    error_message: Some(msg.clone()),
                });
                notify_gui_audit().await;
                bail!("{msg}");
            }
        }
    }

    async fn tool_db_list_databases(&self, args: &Value) -> Result<String> {
        let profile = self.require_profile(args)?;
        let cls = Classification {
            risk: RiskLevel::ReadOnly,
            reason: "列出数据库".into(),
        };
        let _ = self
            .enforce_policy(&profile, "db_list_databases", &cls, "SHOW DATABASES")
            .await?;
        let settings = self.vault.get_settings().unwrap_or_default();
        let dbs = list_databases(
            &self.vault,
            &self.tunnels,
            &profile,
            Duration::from_secs(settings.query_timeout_secs),
        )
        .await
        .map_err(|e| anyhow!(self.redact_for_profile(&profile, &e.to_string())))?;

        Ok(serde_json::to_string_pretty(&json!({
            "alias": profile.alias,
            "databases": dbs
        }))?)
    }

    async fn tool_db_list_tables(&self, args: &Value) -> Result<String> {
        let profile = self.require_profile(args)?;
        let database = args.get("database").and_then(|v| v.as_str());
        let filter = args.get("filter").and_then(|v| v.as_str());
        let cls = Classification {
            risk: RiskLevel::ReadOnly,
            reason: "列出数据表 / Key".into(),
        };
        let _ = self
            .enforce_policy(&profile, "db_list_tables", &cls, "list_tables")
            .await?;

        let settings = self.vault.get_settings().unwrap_or_default();
        let tables = list_tables(
            &self.vault,
            &self.tunnels,
            &profile,
            database,
            filter,
            Duration::from_secs(settings.query_timeout_secs),
        )
        .await
        .map_err(|e| anyhow!(self.redact_for_profile(&profile, &e.to_string())))?;

        Ok(serde_json::to_string_pretty(&json!({
            "alias": profile.alias,
            "database": database,
            "count": tables.len(),
            "tables": tables
        }))?)
    }

    async fn tool_db_describe_table(&self, args: &Value) -> Result<String> {
        let profile = self.require_profile(args)?;
        let table = args
            .get("table")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| anyhow!("Missing required parameter: table"))?;
        let database = args.get("database").and_then(|v| v.as_str());
        let cls = Classification {
            risk: RiskLevel::ReadOnly,
            reason: format!("查看表结构 {table}"),
        };
        let _ = self
            .enforce_policy(&profile, "db_describe_table", &cls, table)
            .await?;

        let settings = self.vault.get_settings().unwrap_or_default();
        let desc = describe_table(
            &self.vault,
            &self.tunnels,
            &profile,
            database,
            table,
            Duration::from_secs(settings.query_timeout_secs),
        )
        .await
        .map_err(|e| anyhow!(self.redact_for_profile(&profile, &e.to_string())))?;

        Ok(serde_json::to_string_pretty(&desc)?)
    }

    async fn tool_db_query(&self, args: &Value) -> Result<String> {
        let profile = self.require_profile(args)?;
        if !profile.kind.is_database() {
            bail!("Alias '{}' is an SSH profile; use ssh_exec instead", profile.alias);
        }
        let sql = args
            .get("sql")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("Missing required parameter: sql"))?;
        let database = args.get("database").and_then(|v| v.as_str());

        let settings = self.vault.get_settings().unwrap_or_default();
        let max_rows = args
            .get("max_rows")
            .and_then(|v| v.as_u64())
            .map(|n| (n as usize).clamp(1, 500))
            .unwrap_or(settings.mcp_max_rows);

        let cls = if profile.kind == ConnectionKind::Redis {
            let parts = keystone_db::redis_driver::parse_command_line(sql);
            classify_redis(&parts)
        } else {
            classify_sql(sql, profile.kind)
        };
        let redacted_sql = self.redact_for_profile(&profile, sql);
        let decision = self
            .enforce_policy(&profile, "db_query", &cls, &redacted_sql)
            .await?;

        let start = Instant::now();
        let res = execute_query(
            &self.vault,
            &self.tunnels,
            &profile,
            database,
            sql,
            QueryOptions {
                max_rows,
                max_cell_chars: 2048,
                timeout: Duration::from_secs(settings.query_timeout_secs),
            },
        )
        .await;
        let elapsed = start.elapsed().as_millis() as u64;

        match res {
            Ok(qr) => {
                let row_cnt = qr.rows.len() as u64;
                let _ = self.vault.record_audit(&NewAuditRecord {
                    source: "mcp".into(),
                    tool: "db_query".into(),
                    alias: profile.alias.clone(),
                    action_summary: truncate_summary(&redacted_sql, 500),
                    risk_level: cls.risk.as_str().into(),
                    decision,
                    elapsed_ms: elapsed,
                    rows_or_bytes: Some(row_cnt),
                    error_message: None,
                });
                notify_gui_audit().await;
                let json_out = serde_json::to_string_pretty(&qr)?;
                Ok(self.redact_for_profile(&profile, &json_out))
            }
            Err(e) => {
                let err_msg = self.redact_for_profile(&profile, &e.to_string());
                let _ = self.vault.record_audit(&NewAuditRecord {
                    source: "mcp".into(),
                    tool: "db_query".into(),
                    alias: profile.alias.clone(),
                    action_summary: truncate_summary(&redacted_sql, 500),
                    risk_level: cls.risk.as_str().into(),
                    decision,
                    elapsed_ms: elapsed,
                    rows_or_bytes: None,
                    error_message: Some(err_msg.clone()),
                });
                notify_gui_audit().await;
                bail!("{err_msg}");
            }
        }
    }

    async fn tool_redis_command(&self, args: &Value) -> Result<String> {
        let profile = self.require_profile(args)?;
        if profile.kind != ConnectionKind::Redis {
            bail!("Alias '{}' is not a Redis connection", profile.alias);
        }
        let cmd_args: Vec<String> = if let Some(arr) = args.get("args").and_then(|v| v.as_array()) {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        } else if let Some(line) = args.get("command").and_then(|v| v.as_str()) {
            keystone_db::redis_driver::parse_command_line(line)
        } else {
            bail!("Missing required parameter: args or command");
        };

        let cls = classify_redis(&cmd_args);
        let preview = self.redact_for_profile(&profile, &cmd_args.join(" "));
        let decision = self
            .enforce_policy(&profile, "redis_command", &cls, &preview)
            .await?;

        let settings = self.vault.get_settings().unwrap_or_default();
        let start = Instant::now();
        let res = execute_redis_command(
            &self.vault,
            &self.tunnels,
            &profile,
            &cmd_args,
            QueryOptions {
                max_rows: settings.mcp_max_rows,
                max_cell_chars: 2048,
                timeout: Duration::from_secs(settings.query_timeout_secs),
            },
        )
        .await;
        let elapsed = start.elapsed().as_millis() as u64;

        match res {
            Ok(qr) => {
                let _ = self.vault.record_audit(&NewAuditRecord {
                    source: "mcp".into(),
                    tool: "redis_command".into(),
                    alias: profile.alias.clone(),
                    action_summary: truncate_summary(&preview, 500),
                    risk_level: cls.risk.as_str().into(),
                    decision,
                    elapsed_ms: elapsed,
                    rows_or_bytes: Some(qr.rows.len() as u64),
                    error_message: None,
                });
                notify_gui_audit().await;
                Ok(self.redact_for_profile(&profile, &serde_json::to_string_pretty(&qr)?))
            }
            Err(e) => {
                let err_msg = self.redact_for_profile(&profile, &e.to_string());
                let _ = self.vault.record_audit(&NewAuditRecord {
                    source: "mcp".into(),
                    tool: "redis_command".into(),
                    alias: profile.alias.clone(),
                    action_summary: truncate_summary(&preview, 500),
                    risk_level: cls.risk.as_str().into(),
                    decision,
                    elapsed_ms: elapsed,
                    rows_or_bytes: None,
                    error_message: Some(err_msg.clone()),
                });
                notify_gui_audit().await;
                bail!("{err_msg}");
            }
        }
    }

    async fn tool_ssh_exec(&self, args: &Value) -> Result<String> {
        let profile = self.require_profile(args)?;
        if profile.kind != ConnectionKind::Ssh {
            bail!("Alias '{}' is not an SSH connection", profile.alias);
        }
        let command = args
            .get("command")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("Missing required parameter: command"))?;

        let settings = self.vault.get_settings().unwrap_or_default();
        let timeout_secs = args
            .get("timeout_secs")
            .and_then(|v| v.as_u64())
            .map(|t| t.clamp(1, 300))
            .unwrap_or(settings.query_timeout_secs);

        let cls = classify_shell(command);
        let redacted_cmd = self.redact_for_profile(&profile, command);
        let decision = self
            .enforce_policy(&profile, "ssh_exec", &cls, &redacted_cmd)
            .await?;

        let start = Instant::now();
        let res = exec_command(
            &self.vault,
            &profile,
            command,
            Duration::from_secs(timeout_secs),
            settings.mcp_max_output_bytes,
        )
        .await;
        let elapsed = start.elapsed().as_millis() as u64;

        match res {
            Ok(mut out) => {
                out.stdout = self.redact_for_profile(&profile, &out.stdout);
                out.stderr = self.redact_for_profile(&profile, &out.stderr);
                let total_bytes = (out.stdout.len() + out.stderr.len()) as u64;
                let _ = self.vault.record_audit(&NewAuditRecord {
                    source: "mcp".into(),
                    tool: "ssh_exec".into(),
                    alias: profile.alias.clone(),
                    action_summary: truncate_summary(&redacted_cmd, 500),
                    risk_level: cls.risk.as_str().into(),
                    decision,
                    elapsed_ms: elapsed,
                    rows_or_bytes: Some(total_bytes),
                    error_message: None,
                });
                notify_gui_audit().await;
                Ok(serde_json::to_string_pretty(&out)?)
            }
            Err(e) => {
                let err_msg = self.redact_for_profile(&profile, &e.to_string());
                let _ = self.vault.record_audit(&NewAuditRecord {
                    source: "mcp".into(),
                    tool: "ssh_exec".into(),
                    alias: profile.alias.clone(),
                    action_summary: truncate_summary(&redacted_cmd, 500),
                    risk_level: cls.risk.as_str().into(),
                    decision,
                    elapsed_ms: elapsed,
                    rows_or_bytes: None,
                    error_message: Some(err_msg.clone()),
                });
                notify_gui_audit().await;
                bail!("{err_msg}");
            }
        }
    }

    async fn tool_sftp_list(&self, args: &Value) -> Result<String> {
        let profile = self.require_profile(args)?;
        let path = args.get("path").and_then(|v| v.as_str()).unwrap_or(".");
        let cls = Classification {
            risk: RiskLevel::ReadOnly,
            reason: format!("SFTP 列出目录 {path}"),
        };
        let _ = self
            .enforce_policy(&profile, "sftp_list", &cls, path)
            .await?;

        let settings = self.vault.get_settings().unwrap_or_default();
        let entries = sftp_list_dir(
            &self.vault,
            &profile,
            path,
            Duration::from_secs(settings.query_timeout_secs),
        )
        .await
        .map_err(|e| anyhow!(self.redact_for_profile(&profile, &e.to_string())))?;

        Ok(serde_json::to_string_pretty(&json!({
            "alias": profile.alias,
            "path": path,
            "count": entries.len(),
            "entries": entries
        }))?)
    }

    async fn tool_sftp_read(&self, args: &Value) -> Result<String> {
        let profile = self.require_profile(args)?;
        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| anyhow!("Missing required parameter: path"))?;
        let settings = self.vault.get_settings().unwrap_or_default();
        let max_bytes = args
            .get("max_bytes")
            .and_then(|v| v.as_u64())
            .map(|n| (n as usize).clamp(256, 256 * 1024))
            .unwrap_or(settings.mcp_max_output_bytes);

        let cls = Classification {
            risk: RiskLevel::ReadOnly,
            reason: format!("SFTP 读取文件 {path}"),
        };
        let _ = self
            .enforce_policy(&profile, "sftp_read", &cls, path)
            .await?;

        let (content, truncated) = sftp_read_text(
            &self.vault,
            &profile,
            path,
            max_bytes,
            Duration::from_secs(settings.query_timeout_secs),
        )
        .await
        .map_err(|e| anyhow!(self.redact_for_profile(&profile, &e.to_string())))?;

        let safe_content = self.redact_for_profile(&profile, &content);
        Ok(serde_json::to_string_pretty(&json!({
            "alias": profile.alias,
            "path": path,
            "truncated": truncated,
            "content": safe_content
        }))?)
    }

    async fn tool_sftp_write(&self, args: &Value) -> Result<String> {
        let profile = self.require_profile(args)?;
        let path = args
            .get("path")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| anyhow!("Missing required parameter: path"))?;
        let content = args
            .get("content")
            .and_then(|v| v.as_str())
            .ok_or_else(|| anyhow!("Missing required parameter: content"))?;

        let cls = Classification {
            risk: RiskLevel::Write,
            reason: format!("SFTP 写入远程文件 {path} ({} 字节)", content.len()),
        };
        let decision = self
            .enforce_policy(&profile, "sftp_write", &cls, path)
            .await?;

        let settings = self.vault.get_settings().unwrap_or_default();
        let start = Instant::now();
        let written = sftp_write_bytes(
            &self.vault,
            &profile,
            path,
            content.as_bytes(),
            Duration::from_secs(settings.query_timeout_secs),
        )
        .await
        .map_err(|e| anyhow!(self.redact_for_profile(&profile, &e.to_string())))?;

        let _ = self.vault.record_audit(&NewAuditRecord {
            source: "mcp".into(),
            tool: "sftp_write".into(),
            alias: profile.alias.clone(),
            action_summary: format!("write {path}"),
            risk_level: "write".into(),
            decision,
            elapsed_ms: start.elapsed().as_millis() as u64,
            rows_or_bytes: Some(written as u64),
            error_message: None,
        });
        notify_gui_audit().await;

        Ok(serde_json::to_string_pretty(&json!({
            "alias": profile.alias,
            "path": path,
            "bytes_written": written
        }))?)
    }

    fn tool_audit_recent(&self, args: &Value) -> Result<String> {
        let alias = args.get("alias").and_then(|v| v.as_str());
        let limit = args
            .get("limit")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize)
            .unwrap_or(20);
        let items = self.vault.list_audits(limit, alias)?;
        Ok(serde_json::to_string_pretty(&json!({
            "count": items.len(),
            "audits": items
        }))?)
    }
}

fn write_json_line<W: Write>(w: &mut W, val: &Value) -> io::Result<()> {
    serde_json::to_writer(&mut *w, val)?;
    w.write_all(b"\n")?;
    w.flush()
}

fn truncate_summary(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}

pub fn tool_definitions() -> Value {
    json!([
        {
            "name": "list_connections",
            "description": "List saved Database and SSH connection aliases in Keystone vault (never returns passwords or private keys).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["mysql", "postgres", "sqlite", "redis", "ssh"] },
                    "env": { "type": "string", "enum": ["prod", "staging", "dev", "local"] },
                    "include_disabled": { "type": "boolean" }
                }
            }
        },
        {
            "name": "test_connection",
            "description": "Test connectivity and measure latency (ms) to a saved connection alias.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "alias": { "type": "string" }
                },
                "required": ["alias"]
            }
        },
        {
            "name": "db_list_databases",
            "description": "List databases/schemas on a saved MySQL, PostgreSQL, SQLite, or Redis connection.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "alias": { "type": "string" }
                },
                "required": ["alias"]
            }
        },
        {
            "name": "db_list_tables",
            "description": "List tables/views (or Redis keys via SCAN) on a saved database connection.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "alias": { "type": "string" },
                    "database": { "type": "string" },
                    "filter": { "type": "string" }
                },
                "required": ["alias"]
            }
        },
        {
            "name": "db_describe_table",
            "description": "Inspect columns, types, keys, and CREATE DDL for a table (or type/TTL/value preview for a Redis key).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "alias": { "type": "string" },
                    "table": { "type": "string" },
                    "database": { "type": "string" }
                },
                "required": ["alias", "table"]
            }
        },
        {
            "name": "db_query",
            "description": "Execute a SQL query (MySQL/PostgreSQL/SQLite) or Redis command on a saved connection alias. Automatically enforces per-connection MCP policy, GUI approval for writes/high-risk SQL, row truncation, and audit logging.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "alias": { "type": "string" },
                    "sql": { "type": "string" },
                    "database": { "type": "string" },
                    "max_rows": { "type": "integer", "minimum": 1, "maximum": 500 }
                },
                "required": ["alias", "sql"]
            }
        },
        {
            "name": "redis_command",
            "description": "Execute a Redis command on a saved Redis connection alias with policy enforcement.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "alias": { "type": "string" },
                    "args": { "type": "array", "items": { "type": "string" } },
                    "command": { "type": "string" }
                },
                "required": ["alias"]
            }
        },
        {
            "name": "ssh_exec",
            "description": "Execute a remote shell command on a saved SSH alias (supports exec & PTY bastion fallback). Enforces per-connection policy and GUI approval for mutations or high-risk commands.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "alias": { "type": "string" },
                    "command": { "type": "string" },
                    "timeout_secs": { "type": "integer", "minimum": 1, "maximum": 300 }
                },
                "required": ["alias", "command"]
            }
        },
        {
            "name": "sftp_list",
            "description": "List files and directories on a remote SSH host via SFTP.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "alias": { "type": "string" },
                    "path": { "type": "string" }
                },
                "required": ["alias"]
            }
        },
        {
            "name": "sftp_read",
            "description": "Read a text file (capped by max_bytes) from a remote SSH host via SFTP.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "alias": { "type": "string" },
                    "path": { "type": "string" },
                    "max_bytes": { "type": "integer" }
                },
                "required": ["alias", "path"]
            }
        },
        {
            "name": "sftp_write",
            "description": "Write text content to a remote file via SFTP (requires write policy / GUI approval).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "alias": { "type": "string" },
                    "path": { "type": "string" },
                    "content": { "type": "string" }
                },
                "required": ["alias", "path", "content"]
            }
        },
        {
            "name": "audit_recent",
            "description": "Query recent Keystone MCP/GUI audit log entries.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "alias": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 100 }
                }
            }
        }
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use keystone_vault::{ConnectionSecretInput, EnvTag, McpPolicy, SshAuthKind, SshExecMode};

    #[tokio::test]
    async fn mcp_e2e_sqlite_policy_and_audit() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "keystone_mcp_e2e_{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&tmp_dir);
        let vault_path = tmp_dir.join("vault.db");
        let sample_db = tmp_dir.join("sample.sqlite");
        let _ = std::fs::remove_file(&vault_path);
        let _ = std::fs::remove_file(&sample_db);

        // Seed a real SQLite table via rusqlite through VaultStore's sibling or direct query
        let vault = VaultStore::open(&vault_path).expect("vault open");
        let prof = ConnectionProfile {
            id: String::new(),
            alias: "demo-sqlite".into(),
            name: "Demo SQLite".into(),
            kind: ConnectionKind::Sqlite,
            env: EnvTag::Local,
            mcp_policy: McpPolicy::ReadOnly,
            host: String::new(),
            port: 0,
            username: String::new(),
            database: Some(sample_db.to_string_lossy().to_string()),
            use_tls: false,
            ssh_auth_kind: SshAuthKind::Password,
            ssh_key_path: None,
            ssh_exec_mode: SshExecMode::Auto,
            jump_host_alias: None,
            tags: vec!["test".into()],
            notes: String::new(),
            favorite: false,
            has_password: false,
            has_passphrase: false,
            has_inline_key: false,
            last_latency_ms: None,
            last_checked_at: None,
            created_at: String::new(),
            updated_at: String::new(),
        };
        let _ = vault
            .upsert_connection(
                prof,
                Some(ConnectionSecretInput {
                    password: Some("NeverLeakThisSecret999".into()),
                    ..Default::default()
                }),
            )
            .expect("upsert");

        let server = McpServer::new(vault.clone());

        // 1. initialize
        let init_resp = server
            .handle_jsonrpc_value(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}))
            .await
            .expect("init");
        assert_eq!(init_resp["result"]["serverInfo"]["name"], "keystone-mcp");

        // 2. list_connections never leaks secrets
        let list_resp = server
            .handle_jsonrpc_value(&json!({
                "jsonrpc":"2.0","id":2,"method":"tools/call",
                "params":{"name":"list_connections","arguments":{}}
            }))
            .await
            .expect("list");
        let list_text = list_resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(list_text.contains("demo-sqlite"));
        assert!(!list_text.contains("NeverLeakThisSecret999"));

        // 3. Read-only SELECT succeeds
        let sel_resp = server
            .handle_jsonrpc_value(&json!({
                "jsonrpc":"2.0","id":3,"method":"tools/call",
                "params":{"name":"db_query","arguments":{"alias":"demo-sqlite","sql":"SELECT 42 AS answer"}}
            }))
            .await
            .expect("select");
        assert_eq!(sel_resp["result"]["isError"], false);
        assert!(sel_resp["result"]["content"][0]["text"].as_str().unwrap().contains("42"));

        // 4. High-risk DROP TABLE is blocked under ReadOnly policy
        let drop_resp = server
            .handle_jsonrpc_value(&json!({
                "jsonrpc":"2.0","id":4,"method":"tools/call",
                "params":{"name":"db_query","arguments":{"alias":"demo-sqlite","sql":"DROP TABLE users"}}
            }))
            .await
            .expect("drop");
        assert_eq!(drop_resp["result"]["isError"], true);

        // 5. Audit log captured both Allowed and Blocked entries
        let audits = vault.list_audits(10, Some("demo-sqlite")).expect("audits");
        assert!(audits.iter().any(|a| a.decision == "Allowed"));
        assert!(audits.iter().any(|a| a.decision == "Blocked"));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
