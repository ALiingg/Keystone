use std::time::Instant;

use anyhow::{Context, Result, bail};
use keystone_vault::ConnectionProfile;
use rusqlite::Connection;
use rusqlite::types::ValueRef;

use crate::{
    ColumnDetail, ColumnMeta, QueryOptions, QueryResult, TableDescription, TableSummary,
    truncate_cell,
};

fn sqlite_path(profile: &ConnectionProfile) -> Result<String> {
    let path = profile
        .database
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(profile.host.as_str())
        .trim();
    if path.is_empty() {
        bail!("SQLite database file path is empty");
    }
    Ok(path.to_string())
}

pub async fn list_databases(profile: &ConnectionProfile) -> Result<Vec<String>> {
    let path = sqlite_path(profile)?;
    tokio::task::spawn_blocking(move || -> Result<Vec<String>> {
        let conn = Connection::open(&path)
            .with_context(|| format!("Failed to open SQLite file {path}"))?;
        let mut stmt = conn.prepare("PRAGMA database_list")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    })
    .await?
}

pub async fn list_tables(profile: &ConnectionProfile) -> Result<Vec<TableSummary>> {
    let path = sqlite_path(profile)?;
    tokio::task::spawn_blocking(move || -> Result<Vec<TableSummary>> {
        let conn = Connection::open(&path)
            .with_context(|| format!("Failed to open SQLite file {path}"))?;
        let mut stmt = conn.prepare(
            "SELECT name, type FROM sqlite_master WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for r in rows {
            let (name, ttype) = r?;
            out.push(TableSummary {
                name,
                table_type: ttype.to_ascii_uppercase(),
                estimated_rows: None,
                extra: None,
            });
        }
        Ok(out)
    })
    .await?
}

pub async fn describe_table(
    profile: &ConnectionProfile,
    table_name: &str,
) -> Result<TableDescription> {
    let path = sqlite_path(profile)?;
    let tbl = table_name.to_string();
    tokio::task::spawn_blocking(move || -> Result<TableDescription> {
        let conn = Connection::open(&path)
            .with_context(|| format!("Failed to open SQLite file {path}"))?;
        let safe = tbl.replace('"', "\"\"");
        let mut stmt = conn.prepare(&format!("PRAGMA table_info(\"{safe}\")"))?;
        let rows = stmt.query_map([], |r| {
            let notnull: i64 = r.get(3)?;
            let pk: i64 = r.get(5)?;
            Ok(ColumnDetail {
                name: r.get(1)?,
                data_type: r.get(2)?,
                nullable: notnull == 0,
                key: if pk > 0 { "PRI".into() } else { String::new() },
                default_value: r.get(4)?,
                extra: String::new(),
            })
        })?;
        let mut columns = Vec::new();
        for r in rows {
            columns.push(r?);
        }
        let ddl: Option<String> = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE name = ?1 LIMIT 1",
                [&tbl],
                |r| r.get(0),
            )
            .ok();
        Ok(TableDescription {
            table_name: tbl,
            columns,
            ddl,
        })
    })
    .await?
}

pub async fn execute_query(
    profile: &ConnectionProfile,
    query: &str,
    opts: QueryOptions,
) -> Result<QueryResult> {
    let path = sqlite_path(profile)?;
    let sql = query.to_string();
    tokio::task::spawn_blocking(move || -> Result<QueryResult> {
        let start = Instant::now();
        let conn = Connection::open(&path)
            .with_context(|| format!("Failed to open SQLite file {path}"))?;
        conn.busy_timeout(opts.timeout)?;

        let mut stmt = conn.prepare(&sql).context("SQLite prepare failed")?;
        let col_count = stmt.column_count();
        if col_count == 0 {
            let affected = stmt.execute([]).context("SQLite execute failed")? as u64;
            return Ok(QueryResult {
                columns: Vec::new(),
                rows: Vec::new(),
                affected_rows: Some(affected),
                elapsed_ms: start.elapsed().as_millis() as u64,
                truncated: false,
                total_rows_seen: 0,
                notice: Some(format!("受影响行数: {affected}")),
            });
        }

        let columns: Vec<ColumnMeta> = (0..col_count)
            .map(|i| ColumnMeta {
                name: stmt.column_name(i).unwrap_or("col").to_string(),
                type_name: "sqlite".to_string(),
            })
            .collect();

        let mut rows_out = Vec::new();
        let mut total_seen = 0usize;
        let mut truncated = false;

        let mut rows = stmt.query([]).context("SQLite query failed")?;
        while let Some(row) = rows.next()? {
            total_seen += 1;
            if rows_out.len() < opts.max_rows {
                let mut vals = Vec::with_capacity(col_count);
                for i in 0..col_count {
                    let v = match row.get_ref(i)? {
                        ValueRef::Null => None,
                        ValueRef::Integer(n) => Some(n.to_string()),
                        ValueRef::Real(f) => Some(f.to_string()),
                        ValueRef::Text(bytes) => Some(truncate_cell(
                            String::from_utf8_lossy(bytes).to_string(),
                            opts.max_cell_chars,
                        )),
                        ValueRef::Blob(bytes) => {
                            let mut hex = String::from("0x");
                            for b in bytes.iter().take(64) {
                                use std::fmt::Write;
                                let _ = write!(&mut hex, "{b:02x}");
                            }
                            if bytes.len() > 64 {
                                hex.push_str("...");
                            }
                            Some(hex)
                        }
                    };
                    vals.push(v);
                }
                rows_out.push(vals);
            } else {
                truncated = true;
            }
        }

        Ok(QueryResult {
            columns,
            rows: rows_out,
            affected_rows: None,
            elapsed_ms: start.elapsed().as_millis() as u64,
            truncated,
            total_rows_seen: total_seen,
            notice: if truncated {
                Some(format!(
                    "结果已截断，仅返回前 {} / {} 行",
                    opts.max_rows, total_seen
                ))
            } else {
                None
            },
        })
    })
    .await?
}
