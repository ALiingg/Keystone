use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use keystone_ssh::TunnelManager;
use keystone_vault::{ConnectionProfile, VaultStore};
use mysql_async::prelude::Queryable;
use mysql_async::{Conn, OptsBuilder, Row, SslOpts, Value};

use crate::{
    ColumnDetail, ColumnMeta, QueryOptions, QueryResult, TableDescription, TableSummary,
    resolve_endpoint, truncate_cell,
};

async fn open_conn(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    database_override: Option<&str>,
    timeout: Duration,
) -> Result<Conn> {
    let (host, port) = resolve_endpoint(vault, tunnels, profile, timeout).await?;
    let secrets = vault.get_secrets(&profile.id)?;

    let mut builder = OptsBuilder::default()
        .ip_or_hostname(host)
        .tcp_port(port)
        .user(if profile.username.is_empty() {
            None
        } else {
            Some(profile.username.clone())
        })
        .pass(secrets.password);

    let db = database_override
        .filter(|s| !s.trim().is_empty())
        .or_else(|| profile.database.as_deref().filter(|s| !s.trim().is_empty()));
    if let Some(db_name) = db {
        builder = builder.db_name(Some(db_name.to_string()));
    }
    if profile.use_tls {
        builder = builder.ssl_opts(SslOpts::default());
    }

    let conn = tokio::time::timeout(timeout, Conn::new(builder))
        .await
        .context("MySQL connect timed out")?
        .context("MySQL connection failed")?;
    Ok(conn)
}

pub async fn list_databases(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    timeout: Duration,
) -> Result<Vec<String>> {
    let mut conn = open_conn(vault, tunnels, profile, None, timeout).await?;
    let rows: Vec<Row> = tokio::time::timeout(timeout, conn.query("SHOW DATABASES"))
        .await
        .context("MySQL SHOW DATABASES timed out")??;
    let _ = conn.disconnect().await;
    Ok(rows
        .into_iter()
        .filter_map(|r| value_to_option_string(&r.unwrap_raw()[0], 256))
        .collect())
}

pub async fn list_tables(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    database: Option<&str>,
    timeout: Duration,
) -> Result<Vec<TableSummary>> {
    let mut conn = open_conn(vault, tunnels, profile, database, timeout).await?;
    let target_db = database
        .filter(|s| !s.trim().is_empty())
        .or_else(|| profile.database.as_deref().filter(|s| !s.trim().is_empty()));

    let rows: Vec<Row> = if let Some(db) = target_db {
        tokio::time::timeout(
            timeout,
            conn.exec(
                "SELECT TABLE_NAME, TABLE_TYPE, TABLE_ROWS, ENGINE FROM information_schema.TABLES WHERE TABLE_SCHEMA = ? ORDER BY TABLE_NAME",
                (db,),
            ),
        )
        .await
        .context("MySQL list tables timed out")??
    } else {
        tokio::time::timeout(
            timeout,
            conn.query(
                "SELECT TABLE_NAME, TABLE_TYPE, TABLE_ROWS, ENGINE FROM information_schema.TABLES WHERE TABLE_SCHEMA = DATABASE() ORDER BY TABLE_NAME",
            ),
        )
        .await
        .context("MySQL list tables timed out")??
    };

    let _ = conn.disconnect().await;
    let mut out = Vec::new();
    for row in rows {
        let vals = row.unwrap_raw();
        let name = vals
            .first()
            .and_then(|v| value_to_option_string(v, 256))
            .unwrap_or_default();
        let ttype = vals
            .get(1)
            .and_then(|v| value_to_option_string(v, 64))
            .unwrap_or_else(|| "TABLE".into());
        let est_rows = vals
            .get(2)
            .and_then(|v| value_to_option_string(v, 64))
            .and_then(|s| s.parse::<u64>().ok());
        let engine = vals.get(3).and_then(|v| value_to_option_string(v, 64));
        if !name.is_empty() {
            out.push(TableSummary {
                name,
                table_type: ttype,
                estimated_rows: est_rows,
                extra: engine,
            });
        }
    }
    Ok(out)
}

pub async fn describe_table(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    database: Option<&str>,
    table_name: &str,
    timeout: Duration,
) -> Result<TableDescription> {
    let mut conn = open_conn(vault, tunnels, profile, database, timeout).await?;
    let safe_ident = sanitize_ident(table_name);
    let col_rows: Vec<Row> = tokio::time::timeout(
        timeout,
        conn.query(format!("SHOW FULL COLUMNS FROM `{safe_ident}`")),
    )
    .await
    .context("MySQL SHOW FULL COLUMNS timed out")??;

    let mut columns = Vec::new();
    for row in col_rows {
        let vals = row.unwrap_raw();
        columns.push(ColumnDetail {
            name: vals
                .first()
                .and_then(|v| value_to_option_string(v, 256))
                .unwrap_or_default(),
            data_type: vals
                .get(1)
                .and_then(|v| value_to_option_string(v, 128))
                .unwrap_or_default(),
            nullable: vals
                .get(3)
                .and_then(|v| value_to_option_string(v, 16))
                .map(|s| s.eq_ignore_ascii_case("YES"))
                .unwrap_or(true),
            key: vals
                .get(4)
                .and_then(|v| value_to_option_string(v, 32))
                .unwrap_or_default(),
            default_value: vals.get(5).and_then(|v| value_to_option_string(v, 256)),
            extra: vals
                .get(6)
                .and_then(|v| value_to_option_string(v, 256))
                .unwrap_or_default(),
        });
    }

    let ddl_rows: Result<Vec<Row>, _> = tokio::time::timeout(
        timeout,
        conn.query(format!("SHOW CREATE TABLE `{safe_ident}`")),
    )
    .await
    .unwrap_or_else(|_| Ok(Vec::new()));
    let ddl = ddl_rows.ok().and_then(|rs| {
        rs.into_iter().next().and_then(|r| {
            let vals = r.unwrap_raw();
            vals.get(1)
                .and_then(|v| value_to_option_string(v, 32 * 1024))
        })
    });

    let _ = conn.disconnect().await;
    Ok(TableDescription {
        table_name: table_name.to_string(),
        columns,
        ddl,
    })
}

pub async fn execute_query(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    database: Option<&str>,
    query: &str,
    opts: QueryOptions,
) -> Result<QueryResult> {
    let start = Instant::now();
    let mut conn = open_conn(vault, tunnels, profile, database, opts.timeout).await?;

    let mut result_set = tokio::time::timeout(opts.timeout, conn.query_iter(query))
        .await
        .context("MySQL query timed out")?
        .context("MySQL query execution failed")?;

    let columns: Vec<ColumnMeta> = result_set
        .columns_ref()
        .iter()
        .map(|c| ColumnMeta {
            name: c.name_str().to_string(),
            type_name: format!("{:?}", c.column_type()),
        })
        .collect();

    let mut rows_out = Vec::new();
    let mut total_seen = 0usize;
    let mut truncated = false;

    while let Some(row) = result_set.next().await? {
        total_seen += 1;
        if rows_out.len() < opts.max_rows {
            let formatted = row
                .unwrap_raw()
                .iter()
                .map(|v| value_to_option_string(v, opts.max_cell_chars))
                .collect();
            rows_out.push(formatted);
        } else {
            truncated = true;
            // Drain remaining rows quickly or stop after cap to avoid huge transfers
            if total_seen >= opts.max_rows + 1000 {
                break;
            }
        }
    }

    let affected = if columns.is_empty() {
        Some(result_set.affected_rows())
    } else {
        None
    };
    drop(result_set);
    let _ = conn.disconnect().await;

    Ok(QueryResult {
        columns,
        rows: rows_out,
        affected_rows: affected,
        elapsed_ms: start.elapsed().as_millis() as u64,
        truncated,
        total_rows_seen: total_seen,
        notice: if truncated {
            Some(format!("结果已截断，仅返回前 {} 行", opts.max_rows))
        } else {
            None
        },
    })
}

fn sanitize_ident(ident: &str) -> String {
    ident.replace('`', "``")
}

fn value_to_option_string(val_opt: &Option<Value>, max_chars: usize) -> Option<String> {
    let val = val_opt.as_ref()?;
    let s = match val {
        Value::NULL => return None,
        Value::Bytes(b) => match std::str::from_utf8(b) {
            Ok(text) => text.to_string(),
            Err(_) => format!("0x{}", hex_encode(b, 64)),
        },
        Value::Int(v) => v.to_string(),
        Value::UInt(v) => v.to_string(),
        Value::Float(v) => v.to_string(),
        Value::Double(v) => v.to_string(),
        Value::Date(y, m, d, h, min, s, us) => {
            if *h == 0 && *min == 0 && *s == 0 && *us == 0 {
                format!("{y:04}-{m:02}-{d:02}")
            } else if *us == 0 {
                format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02}")
            } else {
                format!("{y:04}-{m:02}-{d:02} {h:02}:{min:02}:{s:02}.{us:06}")
            }
        }
        Value::Time(neg, days, h, m, s, us) => {
            let sign = if *neg { "-" } else { "" };
            let total_h = (*days as u64) * 24 + (*h as u64);
            if *us == 0 {
                format!("{sign}{total_h:02}:{m:02}:{s:02}")
            } else {
                format!("{sign}{total_h:02}:{m:02}:{s:02}.{us:06}")
            }
        }
    };
    Some(truncate_cell(s, max_chars))
}

fn hex_encode(bytes: &[u8], max_bytes: usize) -> String {
    let mut out = String::new();
    for b in bytes.iter().take(max_bytes) {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    if bytes.len() > max_bytes {
        out.push_str("...");
    }
    out
}
