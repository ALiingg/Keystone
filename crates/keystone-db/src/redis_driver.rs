use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use keystone_ssh::TunnelManager;
use keystone_vault::{ConnectionProfile, VaultStore};
use redis::{AsyncCommands, Value};

use crate::{
    ColumnDetail, ColumnMeta, QueryOptions, QueryResult, TableDescription, TableSummary,
    resolve_endpoint, truncate_cell,
};

async fn open_redis(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    database_override: Option<&str>,
    timeout: Duration,
) -> Result<redis::aio::MultiplexedConnection> {
    let (host, port) = resolve_endpoint(vault, tunnels, profile, timeout).await?;
    let secrets = vault.get_secrets(&profile.id)?;
    let scheme = if profile.use_tls { "rediss" } else { "redis" };

    let db_str = database_override
        .or(profile.database.as_deref())
        .unwrap_or("0")
        .trim()
        .trim_start_matches("db");
    let db_idx: i64 = db_str.parse().unwrap_or(0);

    let auth_part = match (profile.username.trim(), secrets.password.as_deref()) {
        ("", Some(pw)) if !pw.is_empty() => format!(":{}@", url_escape(pw)),
        (u, Some(pw)) if !u.is_empty() && !pw.is_empty() => {
            format!("{}:{}@", url_escape(u), url_escape(pw))
        }
        (u, _) if !u.is_empty() => format!("{}@", url_escape(u)),
        _ => String::new(),
    };

    let url = format!("{scheme}://{auth_part}{host}:{port}/{db_idx}");
    let client = redis::Client::open(url).context("Invalid Redis connection URL")?;
    let conn = tokio::time::timeout(timeout, client.get_multiplexed_async_connection())
        .await
        .context("Redis connect timed out")?
        .context("Redis connection failed")?;
    Ok(conn)
}

pub fn parse_command_line(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escape = false;

    for ch in input.chars() {
        if escape {
            cur.push(ch);
            escape = false;
            continue;
        }
        if ch == '\\' && !in_single {
            escape = true;
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
            continue;
        }
        if ch.is_whitespace() && !in_single && !in_double {
            if !cur.is_empty() {
                args.push(std::mem::take(&mut cur));
            }
            continue;
        }
        cur.push(ch);
    }
    if !cur.is_empty() {
        args.push(cur);
    }
    args
}

pub async fn scan_keys_as_tables(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    database: Option<&str>,
    filter: Option<&str>,
    timeout: Duration,
) -> Result<Vec<TableSummary>> {
    let mut conn = open_redis(vault, tunnels, profile, database, timeout).await?;
    let pattern = match filter.filter(|s| !s.trim().is_empty()) {
        Some(f) if f.contains('*') => f.to_string(),
        Some(f) => format!("*{f}*"),
        None => "*".to_string(),
    };

    let (_cursor, keys): (u64, Vec<String>) = tokio::time::timeout(
        timeout,
        redis::cmd("SCAN")
            .arg(0)
            .arg("MATCH")
            .arg(&pattern)
            .arg("COUNT")
            .arg(200)
            .query_async(&mut conn),
    )
    .await
    .context("Redis SCAN timed out")??;

    let mut out = Vec::new();
    for key in keys.into_iter().take(200) {
        let ktype: String = redis::cmd("TYPE")
            .arg(&key)
            .query_async(&mut conn)
            .await
            .unwrap_or_else(|_| "unknown".into());
        let ttl: i64 = conn.ttl(&key).await.unwrap_or(-2);
        let ttl_str = if ttl < 0 {
            "TTL ∞".to_string()
        } else {
            format!("TTL {ttl}s")
        };
        out.push(TableSummary {
            name: key,
            table_type: ktype.to_ascii_uppercase(),
            estimated_rows: None,
            extra: Some(ttl_str),
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(out)
}

pub async fn inspect_key(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    database: Option<&str>,
    key: &str,
    timeout: Duration,
) -> Result<TableDescription> {
    let mut conn = open_redis(vault, tunnels, profile, database, timeout).await?;
    let ktype: String = redis::cmd("TYPE").arg(key).query_async(&mut conn).await?;
    let ttl: i64 = conn.ttl(key).await.unwrap_or(-2);
    let preview = match ktype.as_str() {
        "string" => {
            let v: Option<String> = conn.get(key).await.ok();
            v.unwrap_or_default()
        }
        "hash" => {
            let v: Value = redis::cmd("HGETALL").arg(key).query_async(&mut conn).await?;
            format_redis_value(&v, 4096)
        }
        "list" => {
            let v: Value = redis::cmd("LRANGE")
                .arg(key)
                .arg(0)
                .arg(50)
                .query_async(&mut conn)
                .await?;
            format_redis_value(&v, 4096)
        }
        "set" => {
            let v: Value = redis::cmd("SMEMBERS")
                .arg(key)
                .query_async(&mut conn)
                .await?;
            format_redis_value(&v, 4096)
        }
        "zset" => {
            let v: Value = redis::cmd("ZRANGE")
                .arg(key)
                .arg(0)
                .arg(50)
                .arg("WITHSCORES")
                .query_async(&mut conn)
                .await?;
            format_redis_value(&v, 4096)
        }
        _ => format!("<{ktype}>"),
    };

    Ok(TableDescription {
        table_name: key.to_string(),
        columns: vec![
            ColumnDetail {
                name: "type".into(),
                data_type: ktype,
                nullable: false,
                key: String::new(),
                default_value: None,
                extra: String::new(),
            },
            ColumnDetail {
                name: "ttl_seconds".into(),
                data_type: "integer".into(),
                nullable: false,
                key: String::new(),
                default_value: Some(ttl.to_string()),
                extra: String::new(),
            },
        ],
        ddl: Some(truncate_cell(preview, 8192)),
    })
}

pub async fn execute_command(
    vault: &VaultStore,
    tunnels: &TunnelManager,
    profile: &ConnectionProfile,
    args: &[String],
    opts: QueryOptions,
) -> Result<QueryResult> {
    if args.is_empty() {
        bail!("Redis command cannot be empty");
    }
    let start = Instant::now();
    let mut conn = open_redis(vault, tunnels, profile, None, opts.timeout).await?;

    let mut cmd = redis::cmd(&args[0]);
    for a in &args[1..] {
        cmd.arg(a);
    }

    let val: Value = tokio::time::timeout(opts.timeout, cmd.query_async(&mut conn))
        .await
        .context("Redis command timed out")?
        .context("Redis command failed")?;

    let elapsed_ms = start.elapsed().as_millis() as u64;
    match val {
        Value::Array(items) => {
            let total = items.len();
            let truncated = total > opts.max_rows;
            let rows = items
                .into_iter()
                .take(opts.max_rows)
                .enumerate()
                .map(|(i, v)| {
                    vec![
                        Some(i.to_string()),
                        Some(format_redis_value(&v, opts.max_cell_chars)),
                    ]
                })
                .collect();
            Ok(QueryResult {
                columns: vec![
                    ColumnMeta {
                        name: "index".into(),
                        type_name: "int".into(),
                    },
                    ColumnMeta {
                        name: "value".into(),
                        type_name: "redis".into(),
                    },
                ],
                rows,
                affected_rows: None,
                elapsed_ms,
                truncated,
                total_rows_seen: total,
                notice: if truncated {
                    Some(format!("结果已截断，仅返回前 {} / {} 项", opts.max_rows, total))
                } else {
                    None
                },
            })
        }
        other => Ok(QueryResult {
            columns: vec![ColumnMeta {
                name: "reply".into(),
                type_name: "redis".into(),
            }],
            rows: vec![vec![match &other {
                Value::Nil => None,
                _ => Some(format_redis_value(&other, opts.max_cell_chars)),
            }]],
            affected_rows: None,
            elapsed_ms,
            truncated: false,
            total_rows_seen: 1,
            notice: None,
        }),
    }
}

fn format_redis_value(val: &Value, max_chars: usize) -> String {
    let raw = match val {
        Value::Nil => "(nil)".to_string(),
        Value::Int(i) => i.to_string(),
        Value::BulkString(b) => String::from_utf8_lossy(b).to_string(),
        Value::SimpleString(s) => s.clone(),
        Value::Okay => "OK".to_string(),
        Value::Double(f) => f.to_string(),
        Value::Boolean(b) => b.to_string(),
        Value::Array(arr) => {
            let parts: Vec<String> = arr
                .iter()
                .take(100)
                .map(|v| format_redis_value(v, 256))
                .collect();
            serde_json::to_string(&parts).unwrap_or_else(|_| format!("{parts:?}"))
        }
        Value::Map(pairs) => {
            let mut map = serde_json::Map::new();
            for (k, v) in pairs.iter().take(100) {
                map.insert(
                    format_redis_value(k, 128),
                    serde_json::Value::String(format_redis_value(v, 256)),
                );
            }
            serde_json::Value::Object(map).to_string()
        }
        Value::Set(items) => {
            let parts: Vec<String> = items
                .iter()
                .take(100)
                .map(|v| format_redis_value(v, 256))
                .collect();
            serde_json::to_string(&parts).unwrap_or_else(|_| format!("{parts:?}"))
        }
        other => format!("{other:?}"),
    };
    truncate_cell(raw, max_chars)
}

fn url_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                use std::fmt::Write;
                let _ = write!(&mut out, "%{b:02X}");
            }
        }
    }
    out
}
