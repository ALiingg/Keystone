use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionKind {
    MySql,
    Postgres,
    Sqlite,
    Redis,
    Ssh,
}

impl ConnectionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::MySql => "mysql",
            Self::Postgres => "postgres",
            Self::Sqlite => "sqlite",
            Self::Redis => "redis",
            Self::Ssh => "ssh",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::MySql => "MySQL",
            Self::Postgres => "PostgreSQL",
            Self::Sqlite => "SQLite",
            Self::Redis => "Redis",
            Self::Ssh => "SSH",
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            Self::MySql => 3306,
            Self::Postgres => 5432,
            Self::Sqlite => 0,
            Self::Redis => 6379,
            Self::Ssh => 22,
        }
    }

    pub fn is_database(self) -> bool {
        !matches!(self, Self::Ssh)
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "mysql" | "mariadb" => Self::MySql,
            "postgres" | "postgresql" | "pg" => Self::Postgres,
            "sqlite" | "sqlite3" => Self::Sqlite,
            "redis" => Self::Redis,
            _ => Self::Ssh,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvTag {
    Prod,
    Staging,
    Dev,
    Local,
}

impl EnvTag {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Prod => "prod",
            Self::Staging => "staging",
            Self::Dev => "dev",
            Self::Local => "local",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Prod => "PROD",
            Self::Staging => "STAGING",
            Self::Dev => "DEV",
            Self::Local => "LOCAL",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "prod" | "production" => Self::Prod,
            "staging" | "stage" | "uat" => Self::Staging,
            "local" => Self::Local,
            _ => Self::Dev,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpPolicy {
    Disabled,
    ReadOnly,
    ConfirmWrites,
    ConfirmHighRisk,
}

impl Default for McpPolicy {
    fn default() -> Self {
        Self::ReadOnly
    }
}

impl McpPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::ReadOnly => "read_only",
            Self::ConfirmWrites => "confirm_writes",
            Self::ConfirmHighRisk => "confirm_high_risk",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Disabled => "禁止 AI",
            Self::ReadOnly => "仅只读",
            Self::ConfirmWrites => "写入需审批",
            Self::ConfirmHighRisk => "高危需审批",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "disabled" | "deny" | "off" => Self::Disabled,
            "confirm_writes" | "confirm" => Self::ConfirmWrites,
            "confirm_high_risk" | "controlled" => Self::ConfirmHighRisk,
            _ => Self::ReadOnly,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SshAuthKind {
    Password,
    PrivateKeyFile,
    PrivateKeyInline,
}

impl Default for SshAuthKind {
    fn default() -> Self {
        Self::Password
    }
}

impl SshAuthKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::PrivateKeyFile => "private_key_file",
            Self::PrivateKeyInline => "private_key_inline",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "private_key_file" | "key_file" | "key" => Self::PrivateKeyFile,
            "private_key_inline" | "key_inline" => Self::PrivateKeyInline,
            _ => Self::Password,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SshExecMode {
    Auto,
    Exec,
    PtyShell,
}

impl Default for SshExecMode {
    fn default() -> Self {
        Self::Auto
    }
}

impl SshExecMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Exec => "exec",
            Self::PtyShell => "pty_shell",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "exec" => Self::Exec,
            "pty_shell" | "pty" => Self::PtyShell,
            _ => Self::Auto,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionProfile {
    pub id: String,
    pub alias: String,
    pub name: String,
    pub kind: ConnectionKind,
    pub env: EnvTag,
    pub mcp_policy: McpPolicy,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub database: Option<String>,
    pub use_tls: bool,
    pub ssh_auth_kind: SshAuthKind,
    pub ssh_key_path: Option<String>,
    pub ssh_exec_mode: SshExecMode,
    /// For SSH: ProxyJump alias. For DB: SSH tunnel bastion alias.
    pub jump_host_alias: Option<String>,
    pub tags: Vec<String>,
    pub notes: String,
    #[serde(default)]
    pub favorite: bool,
    pub has_password: bool,
    pub has_passphrase: bool,
    pub has_inline_key: bool,
    pub last_latency_ms: Option<u64>,
    pub last_checked_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

impl ConnectionProfile {
    pub fn endpoint_display(&self) -> String {
        match self.kind {
            ConnectionKind::Sqlite => self
                .database
                .clone()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| self.host.clone()),
            _ => {
                if self.port > 0 {
                    format!("{}:{}", self.host, self.port)
                } else {
                    self.host.clone()
                }
            }
        }
    }

    pub fn safe_mcp_summary(&self) -> serde_json::Value {
        serde_json::json!({
            "alias": self.alias,
            "name": self.name,
            "kind": self.kind.as_str(),
            "env": self.env.as_str(),
            "mcp_policy": self.mcp_policy.as_str(),
            "endpoint": self.endpoint_display(),
            "database": self.database,
            "via_tunnel": self.jump_host_alias,
            "use_tls": self.use_tls,
            "tags": self.tags,
            "last_latency_ms": self.last_latency_ms,
        })
    }
}

/// Write-only secret payload passed when saving a connection.
#[derive(Default, Clone)]
pub struct ConnectionSecretInput {
    pub password: Option<String>,
    pub passphrase: Option<String>,
    pub inline_private_key: Option<String>,
}

impl fmt::Debug for ConnectionSecretInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectionSecretInput")
            .field("password", &self.password.as_ref().map(|_| "[REDACTED]"))
            .field("passphrase", &self.passphrase.as_ref().map(|_| "[REDACTED]"))
            .field(
                "inline_private_key",
                &self.inline_private_key.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

/// Decrypted in-memory secrets used strictly at connect time.
#[derive(Default, Clone)]
pub struct ResolvedSecrets {
    pub password: Option<String>,
    pub passphrase: Option<String>,
    pub inline_private_key: Option<String>,
}

impl ResolvedSecrets {
    pub fn non_empty_values(&self) -> Vec<&str> {
        let mut out = Vec::new();
        if let Some(p) = self.password.as_deref() {
            if p.len() >= 4 {
                out.push(p);
            }
        }
        if let Some(p) = self.passphrase.as_deref() {
            if p.len() >= 4 {
                out.push(p);
            }
        }
        if let Some(k) = self.inline_private_key.as_deref() {
            if k.len() >= 16 {
                out.push(k);
            }
        }
        out
    }
}

impl fmt::Debug for ResolvedSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResolvedSecrets")
            .field("password", &self.password.as_ref().map(|_| "[REDACTED]"))
            .field("passphrase", &self.passphrase.as_ref().map(|_| "[REDACTED]"))
            .field(
                "inline_private_key",
                &self.inline_private_key.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditRecord {
    pub id: i64,
    pub timestamp: String,
    pub source: String,
    pub tool: String,
    pub alias: String,
    pub action_summary: String,
    pub risk_level: String,
    pub decision: String,
    pub elapsed_ms: u64,
    pub rows_or_bytes: Option<u64>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewAuditRecord {
    pub source: String,
    pub tool: String,
    pub alias: String,
    pub action_summary: String,
    pub risk_level: String,
    pub decision: String,
    pub elapsed_ms: u64,
    pub rows_or_bytes: Option<u64>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryHistoryItem {
    pub id: i64,
    pub alias: String,
    pub query_text: String,
    pub elapsed_ms: u64,
    pub row_count: Option<u64>,
    pub succeeded: bool,
    pub executed_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreference {
    System,
    Light,
    Dark,
}

impl Default for ThemePreference {
    fn default() -> Self {
        Self::System
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme_mode: ThemePreference,
    pub mcp_max_rows: usize,
    pub mcp_max_output_bytes: usize,
    pub query_timeout_secs: u64,
    pub auto_launch_approval_ui: bool,
    pub minimize_to_tray: bool,
    pub external_terminal: String,
    pub terminal_theme: String,
    pub terminal_font_size: f32,
    pub copy_on_select: bool,
    pub reduce_motion: bool,
    pub auto_check_updates: bool,
    pub update_proxy_url: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme_mode: ThemePreference::System,
            mcp_max_rows: 100,
            mcp_max_output_bytes: 32 * 1024,
            query_timeout_secs: 30,
            auto_launch_approval_ui: true,
            minimize_to_tray: false,
            external_terminal: "wt.exe".to_string(),
            terminal_theme: "night-owl".to_string(),
            terminal_font_size: 13.5,
            copy_on_select: true,
            reduce_motion: false,
            auto_check_updates: true,
            update_proxy_url: String::new(),
        }
    }
}
