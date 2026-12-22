use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use keystone_ssh::TunnelManager;
use keystone_vault::{ConnectionProfile, VaultStore};
use tokio_postgres::types::Type;
use tokio_postgres::{Client, Config, NoTls, Row};

use crate::{
    ColumnDetail, ColumnMeta, QueryOptions, QueryResult, TableDescription, TableSummary,
    resolve_endpoint, truncate_cell,
};

async fn open_client(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    database_override: Option<&str>,
    timeout: Duration,
) -> Result<Client> {
    let (host, port) = resolve_endpoint(vault, tunnels, profile, timeout).await?;
    let secrets = vault.get_secrets(&profile.id)?;

    let mut cfg = Config::new();
    cfg.host(&host);
    cfg.port(port);
    if !profile.username.is_empty() {
        cfg.user(&profile.username);
    }
    if let Some(pw) = secrets.password.as_deref() {
        cfg.password(pw);
    }
    let db = database_override
        .filter(|s| !s.trim().is_empty())
        .or_else(|| profile.database.as_deref().filter(|s| !s.trim().is_empty()))
        .unwrap_or("postgres");
    cfg.dbname(db);
    cfg.connect_timeout(timeout);

    if profile.use_tls {
        let mut root_store = rustls::RootCertStore::empty();
        root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        let tls_cfg = rustls::ClientConfig::builder()
            .with_root_certificates(root_store)
            .with_no_client_auth();
        let tls = tokio_postgres_rustls::MakeRustlsConnect::new(tls_cfg);
        let (client, connection) = tokio::time::timeout(timeout, cfg.connect(tls))
            .await
            .context("PostgreSQL TLS connect timed out")?
            .context("PostgreSQL TLS connection failed")?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        Ok(client)
    } else {
        let (client, connection) = tokio::time::timeout(timeout, cfg.connect(NoTls))
            .await
            .context("PostgreSQL connect timed out")?
            .context("PostgreSQL connection failed")?;
        tokio::spawn(async move {
            let _ = connection.await;
        });
        Ok(client)
    }
}

pub async fn list_databases(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    timeout: Duration,
) -> Result<Vec<String>> {
    let client = open_client(vault, tunnels, profile, None, timeout).await?;
    let rows = tokio::time::timeout(
        timeout,
        client.query(
            "SELECT datname FROM pg_database WHERE datistemplate = false ORDER BY datname",
            &[],
        ),
    )
    .await
    .context("PostgreSQL list databases timed out")??;
    Ok(rows.into_iter().map(|r| r.get::<_, String>(0)).collect())
}

pub async fn list_tables(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    database: Option<&str>,
    timeout: Duration,
) -> Result<Vec<TableSummary>> {
    let client = open_client(vault, tunnels, profile, database, timeout).await?;
    let rows = tokio::time::timeout(
        timeout,
        client.query(
            r#"
            SELECT
                t.table_schema || '.' || t.table_name AS full_name,
                t.table_type,
                COALESCE(c.reltuples::bigint, 0) AS est_rows
            FROM information_schema.tables t
            LEFT JOIN pg_namespace n ON n.nspname = t.table_schema
            LEFT JOIN pg_class c ON c.relnamespace = n.oid AND c.relname = t.table_name
            WHERE t.table_schema NOT IN ('pg_catalog', 'information_schema')
            ORDER BY full_name
            "#,
            &[],
        ),
    )
    .await
    .context("PostgreSQL list tables timed out")??;

    Ok(rows
        .into_iter()
        .map(|r| {
            let est: i64 = r.get(2);
            TableSummary {
                name: r.get(0),
                table_type: r.get(1),
                estimated_rows: if est >= 0 { Some(est as u64) } else { None },
                extra: None,
            }
        })
        .collect())
}

pub async fn describe_table(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    database: Option<&str>,
    table_name: &str,
    timeout: Duration,
) -> Result<TableDescription> {
    let client = open_client(vault, tunnels, profile, database, timeout).await?;
    let (schema, tbl) = if let Some((s, t)) = table_name.split_once('.') {
        (s, t)
    } else {
        ("public", table_name)
    };
    let rows = tokio::time::timeout(
        timeout,
        client.query(
            r#"
            SELECT column_name, data_type, is_nullable, column_default
            FROM information_schema.columns
            WHERE table_schema = $1 AND table_name = $2
            ORDER BY ordinal_position
            "#,
            &[&schema, &tbl],
        ),
    )
    .await
    .context("PostgreSQL describe table timed out")??;

    let columns = rows
        .into_iter()
        .map(|r| {
            let nullable_s: String = r.get(2);
            ColumnDetail {
                name: r.get(0),
                data_type: r.get(1),
                nullable: nullable_s.eq_ignore_ascii_case("YES"),
                key: String::new(),
                default_value: r.get(3),
                extra: String::new(),
            }
        })
        .collect();

    Ok(TableDescription {
        table_name: format!("{schema}.{tbl}"),
        columns,
        ddl: None,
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
    let client = open_client(vault, tunnels, profile, database, opts.timeout).await?;

    // Try prepared query first so we get rich column metadata; fall back to simple_query for multi-statement / commands
    let stmt_res = tokio::time::timeout(opts.timeout, client.prepare(query)).await;
    if let Ok(Ok(stmt)) = stmt_res {
        let columns: Vec<ColumnMeta> = stmt
            .columns()
            .iter()
            .map(|c| ColumnMeta {
                name: c.name().to_string(),
                type_name: c.type_().name().to_string(),
            })
            .collect();

        if columns.is_empty() {
            let affected = tokio::time::timeout(opts.timeout, client.execute(&stmt, &[]))
                .await
                .context("PostgreSQL execute timed out")?
                .context("PostgreSQL execute failed")?;
            return Ok(QueryResult {
                columns,
                rows: Vec::new(),
                affected_rows: Some(affected),
                elapsed_ms: start.elapsed().as_millis() as u64,
                truncated: false,
                total_rows_seen: 0,
                notice: Some(format!("受影响行数: {affected}")),
            });
        }

        let rows = tokio::time::timeout(opts.timeout, client.query(&stmt, &[]))
            .await
            .context("PostgreSQL query timed out")?
            .context("PostgreSQL query failed")?;

        let total_seen = rows.len();
        let truncated = total_seen > opts.max_rows;
        let mut out_rows = Vec::with_capacity(total_seen.min(opts.max_rows));
        for row in rows.into_iter().take(opts.max_rows) {
            let mut vals = Vec::with_capacity(columns.len());
            for idx in 0..columns.len() {
                vals.push(pg_cell_to_string(&row, idx, opts.max_cell_chars));
            }
            out_rows.push(vals);
        }

        return Ok(QueryResult {
            columns,
            rows: out_rows,
            affected_rows: None,
            elapsed_ms: start.elapsed().as_millis() as u64,
            truncated,
            total_rows_seen: total_seen,
            notice: if truncated {
                Some(format!("结果已截断，仅返回前 {} / {} 行", opts.max_rows, total_seen))
            } else {
                None
            },
        });
    }

    // Fallback: simple_query (returns text values natively for every Postgres type!)
    let msgs = tokio::time::timeout(opts.timeout, client.simple_query(query))
        .await
        .context("PostgreSQL simple_query timed out")?
        .context("PostgreSQL simple_query failed")?;

    let mut columns: Vec<ColumnMeta> = Vec::new();
    let mut out_rows = Vec::new();
    let mut total_seen = 0usize;
    let mut truncated = false;
    let mut affected = None;

    for msg in msgs {
        match msg {
            tokio_postgres::SimpleQueryMessage::Row(row) => {
                if columns.is_empty() {
                    columns = row
                        .columns()
                        .iter()
                        .map(|c| ColumnMeta {
                            name: c.name().to_string(),
                            type_name: "text".to_string(),
                        })
                        .collect();
                }
                total_seen += 1;
                if out_rows.len() < opts.max_rows {
                    let vals = (0..row.len())
                        .map(|i| row.get(i).map(|s| truncate_cell(s.to_string(), opts.max_cell_chars)))
                        .collect();
                    out_rows.push(vals);
                } else {
                    truncated = true;
                }
            }
            tokio_postgres::SimpleQueryMessage::CommandComplete(n) => {
                affected = Some(n);
            }
            _ => {}
        }
    }

    Ok(QueryResult {
        columns,
        rows: out_rows,
        affected_rows: affected,
        elapsed_ms: start.elapsed().as_millis() as u64,
        truncated,
        total_rows_seen: total_seen,
        notice: if truncated {
            Some(format!("结果已截断，仅返回前 {} / {} 行", opts.max_rows, total_seen))
        } else {
            None
        },
    })
}

fn pg_cell_to_string(row: &Row, idx: usize, max_chars: usize) -> Option<String> {
    let col_type = row.columns()[idx].type_();
    let s = match *col_type {
        Type::BOOL => row.try_get::<_, Option<bool>>(idx).ok().flatten()?.to_string(),
        Type::INT2 => row.try_get::<_, Option<i16>>(idx).ok().flatten()?.to_string(),
        Type::INT4 => row.try_get::<_, Option<i32>>(idx).ok().flatten()?.to_string(),
        Type::INT8 => row.try_get::<_, Option<i64>>(idx).ok().flatten()?.to_string(),
        Type::FLOAT4 => row.try_get::<_, Option<f32>>(idx).ok().flatten()?.to_string(),
        Type::FLOAT8 => row.try_get::<_, Option<f64>>(idx).ok().flatten()?.to_string(),
        Type::UUID => row
            .try_get::<_, Option<uuid::Uuid>>(idx)
            .ok()
            .flatten()?
            .to_string(),
        Type::JSON | Type::JSONB => row
            .try_get::<_, Option<serde_json::Value>>(idx)
            .ok()
            .flatten()?
            .to_string(),
        Type::TIMESTAMP => row
            .try_get::<_, Option<chrono::NaiveDateTime>>(idx)
            .ok()
            .flatten()?
            .to_string(),
        Type::TIMESTAMPTZ => row
            .try_get::<_, Option<chrono::DateTime<chrono::Utc>>>(idx)
            .ok()
            .flatten()?
            .to_rfc3339(),
        Type::DATE => row
            .try_get::<_, Option<chrono::NaiveDate>>(idx)
            .ok()
            .flatten()?
            .to_string(),
        Type::TIME => row
            .try_get::<_, Option<chrono::NaiveTime>>(idx)
            .ok()
            .flatten()?
            .to_string(),
        Type::BYTEA => {
            let bytes = row.try_get::<_, Option<Vec<u8>>>(idx).ok().flatten()?;
            let mut hex = String::from("0x");
            for b in bytes.iter().take(64) {
                use std::fmt::Write;
                let _ = write!(&mut hex, "{b:02x}");
            }
            if bytes.len() > 64 {
                hex.push_str("...");
            }
            hex
        }
        _ => {
            if let Ok(opt_s) = row.try_get::<_, Option<String>>(idx) {
                opt_s?
            } else {
                format!("<{}>", col_type.name())
            }
        }
    };
    Some(truncate_cell(s, max_chars))
}

#[allow(dead_code)]
fn _keep_arc_import(_: Arc<()>) {}
