pub mod mysql;
pub mod postgres;
pub mod redis_driver;
pub mod sqlite;

use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use keystone_ssh::TunnelManager;
use keystone_vault::{ConnectionKind, ConnectionProfile, VaultStore};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnMeta {
    pub name: String,
    pub type_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryResult {
    pub columns: Vec<ColumnMeta>,
    pub rows: Vec<Vec<Option<String>>>,
    pub affected_rows: Option<u64>,
    pub elapsed_ms: u64,
    pub truncated: bool,
    pub total_rows_seen: usize,
    pub notice: Option<String>,
}

impl QueryResult {
    pub fn message(msg: impl Into<String>, elapsed_ms: u64) -> Self {
        Self {
            columns: vec![ColumnMeta {
                name: "result".into(),
                type_name: "text".into(),
            }],
            rows: vec![vec![Some(msg.into())]],
            affected_rows: None,
            elapsed_ms,
            truncated: false,
            total_rows_seen: 1,
            notice: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableSummary {
    pub name: String,
    pub table_type: String,
    pub estimated_rows: Option<u64>,
    pub extra: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnDetail {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    pub key: String,
    pub default_value: Option<String>,
    pub extra: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableDescription {
    pub table_name: String,
    pub columns: Vec<ColumnDetail>,
    pub ddl: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct QueryOptions {
    pub max_rows: usize,
    pub max_cell_chars: usize,
    pub timeout: Duration,
}

impl Default for QueryOptions {
    fn default() -> Self {
        Self {
            max_rows: 500,
            max_cell_chars: 4096,
            timeout: Duration::from_secs(30),
        }
    }
}

pub(crate) async fn resolve_endpoint(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    timeout: Duration,
) -> Result<(String, u16)> {
    let port = if profile.port == 0 {
        profile.kind.default_port()
    } else {
        profile.port
    };
    if let Some(jump_alias) = profile
        .jump_host_alias
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        let tunnel = tunnels
            .ensure_tunnel(
                vault,
                jump_alias,
                &profile.host,
                port,
                None,
                Some(profile.alias.clone()),
                timeout,
            )
            .await?;
        Ok(("127.0.0.1".to_string(), tunnel.local_port))
    } else {
        Ok((profile.host.clone(), port))
    }
}

pub(crate) fn truncate_cell(s: String, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s
    } else {
        let mut out: String = s.chars().take(max_chars).collect();
        out.push_str("…[truncated]");
        out
    }
}

pub async fn test_db_connection(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    timeout: Duration,
) -> Result<u64> {
    let start = Instant::now();
    match profile.kind {
        ConnectionKind::MySql => {
            let _ = execute_query(
                vault,
                tunnels,
                profile,
                None,
                "SELECT 1",
                QueryOptions {
                    max_rows: 1,
                    max_cell_chars: 256,
                    timeout,
                },
            )
            .await?;
        }
        ConnectionKind::Postgres => {
            let _ = execute_query(
                vault,
                tunnels,
                profile,
                None,
                "SELECT 1",
                QueryOptions {
                    max_rows: 1,
                    max_cell_chars: 256,
                    timeout,
                },
            )
            .await?;
        }
        ConnectionKind::Sqlite => {
            let _ = sqlite::execute_query(
                profile,
                "SELECT 1",
                QueryOptions {
                    max_rows: 1,
                    max_cell_chars: 256,
                    timeout,
                },
            )
            .await?;
        }
        ConnectionKind::Redis => {
            let _ = redis_driver::execute_command(
                vault,
                tunnels,
                profile,
                &["PING".to_string()],
                QueryOptions {
                    max_rows: 1,
                    max_cell_chars: 256,
                    timeout,
                },
            )
            .await?;
        }
        ConnectionKind::Ssh => bail!("Use keystone-ssh to test SSH connections"),
    }
    Ok(start.elapsed().as_millis() as u64)
}

pub async fn list_databases(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    timeout: Duration,
) -> Result<Vec<String>> {
    match profile.kind {
        ConnectionKind::MySql => mysql::list_databases(vault, tunnels, profile, timeout).await,
        ConnectionKind::Postgres => {
            postgres::list_databases(vault, tunnels, profile, timeout).await
        }
        ConnectionKind::Sqlite => sqlite::list_databases(profile).await,
        ConnectionKind::Redis => Ok((0..16).map(|i| format!("db{i}")).collect()),
        ConnectionKind::Ssh => bail!("SSH profile is not a database"),
    }
}

pub async fn list_tables(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    database: Option<&str>,
    filter: Option<&str>,
    timeout: Duration,
) -> Result<Vec<TableSummary>> {
    let mut tables = match profile.kind {
        ConnectionKind::MySql => {
            mysql::list_tables(vault, tunnels, profile, database, timeout).await?
        }
        ConnectionKind::Postgres => {
            postgres::list_tables(vault, tunnels, profile, database, timeout).await?
        }
        ConnectionKind::Sqlite => sqlite::list_tables(profile).await?,
        ConnectionKind::Redis => {
            redis_driver::scan_keys_as_tables(vault, tunnels, profile, database, filter, timeout)
                .await?
        }
        ConnectionKind::Ssh => bail!("SSH profile is not a database"),
    };

    if let Some(kw) = filter.filter(|s| !s.trim().is_empty()) {
        let lower = kw.to_ascii_lowercase();
        tables.retain(|t| t.name.to_ascii_lowercase().contains(&lower));
    }
    Ok(tables)
}

pub async fn describe_table(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    database: Option<&str>,
    table_name: &str,
    timeout: Duration,
) -> Result<TableDescription> {
    match profile.kind {
        ConnectionKind::MySql => {
            mysql::describe_table(vault, tunnels, profile, database, table_name, timeout).await
        }
        ConnectionKind::Postgres => {
            postgres::describe_table(vault, tunnels, profile, database, table_name, timeout).await
        }
        ConnectionKind::Sqlite => sqlite::describe_table(profile, table_name).await,
        ConnectionKind::Redis => {
            redis_driver::inspect_key(vault, tunnels, profile, database, table_name, timeout).await
        }
        ConnectionKind::Ssh => bail!("SSH profile is not a database"),
    }
}

pub async fn execute_query(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    database: Option<&str>,
    query: &str,
    opts: QueryOptions,
) -> Result<QueryResult> {
    match profile.kind {
        ConnectionKind::MySql => {
            mysql::execute_query(vault, tunnels, profile, database, query, opts).await
        }
        ConnectionKind::Postgres => {
            postgres::execute_query(vault, tunnels, profile, database, query, opts).await
        }
        ConnectionKind::Sqlite => sqlite::execute_query(profile, query, opts).await,
        ConnectionKind::Redis => {
            let args = redis_driver::parse_command_line(query);
            redis_driver::execute_command(vault, tunnels, profile, &args, opts).await
        }
        ConnectionKind::Ssh => bail!("SSH profile does not support database queries"),
    }
}

pub async fn execute_redis_command(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    args: &[String],
    opts: QueryOptions,
) -> Result<QueryResult> {
    redis_driver::execute_command(vault, tunnels, profile, args, opts).await
}
