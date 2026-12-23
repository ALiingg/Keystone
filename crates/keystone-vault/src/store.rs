use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

use crate::dpapi;
use crate::model::*;

pub fn default_data_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        PathBuf::from(appdata).join("Keystone")
    } else if let Ok(home) = std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")) {
        PathBuf::from(home).join(".keystone")
    } else {
        PathBuf::from(".keystone")
    }
}

pub fn default_vault_path() -> PathBuf {
    default_data_dir().join("vault.db")
}

#[derive(Clone)]
pub struct VaultStore {
    db_path: PathBuf,
}

impl VaultStore {
    pub fn open_default() -> Result<Self> {
        Self::open(default_vault_path())
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let db_path = path.as_ref().to_path_buf();
        if let Some(parent) = db_path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create vault directory {}", parent.display()))?;
        }
        let store = Self { db_path };
        store.init_schema()?;
        Ok(store)
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    fn conn(&self) -> Result<Connection> {
        let conn = Connection::open(&self.db_path)
            .with_context(|| format!("Failed to open vault DB {}", self.db_path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(conn)
    }

    fn init_schema(&self) -> Result<()> {
        let conn = self.conn()?;
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS connections (
                id TEXT PRIMARY KEY,
                alias TEXT NOT NULL UNIQUE,
                name TEXT NOT NULL,
                kind TEXT NOT NULL,
                env TEXT NOT NULL,
                mcp_policy TEXT NOT NULL,
                host TEXT NOT NULL,
                port INTEGER NOT NULL,
                username TEXT NOT NULL,
                database_name TEXT,
                use_tls INTEGER NOT NULL DEFAULT 0,
                ssh_auth_kind TEXT NOT NULL DEFAULT 'password',
                ssh_key_path TEXT,
                ssh_exec_mode TEXT NOT NULL DEFAULT 'auto',
                jump_host_alias TEXT,
                tags_json TEXT NOT NULL DEFAULT '[]',
                notes TEXT NOT NULL DEFAULT '',
                last_latency_ms INTEGER,
                last_checked_at TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS secrets (
                connection_id TEXT NOT NULL,
                secret_kind TEXT NOT NULL,
                ciphertext TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                PRIMARY KEY (connection_id, secret_kind),
                FOREIGN KEY (connection_id) REFERENCES connections(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS audit_logs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp TEXT NOT NULL,
                source TEXT NOT NULL,
                tool TEXT NOT NULL,
                alias TEXT NOT NULL,
                action_summary TEXT NOT NULL,
                risk_level TEXT NOT NULL,
                decision TEXT NOT NULL,
                elapsed_ms INTEGER NOT NULL,
                rows_or_bytes INTEGER,
                error_message TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_audit_logs_ts ON audit_logs(timestamp DESC);
            CREATE INDEX IF NOT EXISTS idx_audit_logs_alias ON audit_logs(alias);

            CREATE TABLE IF NOT EXISTS query_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                alias TEXT NOT NULL,
                query_text TEXT NOT NULL,
                elapsed_ms INTEGER NOT NULL,
                row_count INTEGER,
                succeeded INTEGER NOT NULL,
                executed_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value_json TEXT NOT NULL
            );
            "#,
        )?;
        // Non-destructive migration for existing vault.db files
        let _ = conn.execute(
            "ALTER TABLE connections ADD COLUMN favorite INTEGER NOT NULL DEFAULT 0",
            [],
        );
        Ok(())
    }

    pub fn list_connections(&self) -> Result<Vec<ConnectionProfile>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            r#"
            SELECT
                c.id, c.alias, c.name, c.kind, c.env, c.mcp_policy,
                c.host, c.port, c.username, c.database_name, c.use_tls,
                c.ssh_auth_kind, c.ssh_key_path, c.ssh_exec_mode, c.jump_host_alias,
                c.tags_json, c.notes, c.last_latency_ms, c.last_checked_at,
                c.created_at, c.updated_at,
                EXISTS(SELECT 1 FROM secrets s WHERE s.connection_id = c.id AND s.secret_kind = 'password') AS has_password,
                EXISTS(SELECT 1 FROM secrets s WHERE s.connection_id = c.id AND s.secret_kind = 'passphrase') AS has_passphrase,
                EXISTS(SELECT 1 FROM secrets s WHERE s.connection_id = c.id AND s.secret_kind = 'inline_key') AS has_inline_key,
                c.favorite
            FROM connections c
            ORDER BY c.favorite DESC, c.kind ASC, c.alias ASC
            "#,
        )?;
        let rows = stmt.query_map([], map_profile_row)?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok(items)
    }

    pub fn get_by_alias(&self, alias: &str) -> Result<Option<ConnectionProfile>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            r#"
            SELECT
                c.id, c.alias, c.name, c.kind, c.env, c.mcp_policy,
                c.host, c.port, c.username, c.database_name, c.use_tls,
                c.ssh_auth_kind, c.ssh_key_path, c.ssh_exec_mode, c.jump_host_alias,
                c.tags_json, c.notes, c.last_latency_ms, c.last_checked_at,
                c.created_at, c.updated_at,
                EXISTS(SELECT 1 FROM secrets s WHERE s.connection_id = c.id AND s.secret_kind = 'password') AS has_password,
                EXISTS(SELECT 1 FROM secrets s WHERE s.connection_id = c.id AND s.secret_kind = 'passphrase') AS has_passphrase,
                EXISTS(SELECT 1 FROM secrets s WHERE s.connection_id = c.id AND s.secret_kind = 'inline_key') AS has_inline_key,
                c.favorite
            FROM connections c
            WHERE c.alias = ?1
            "#,
        )?;
        stmt.query_row([alias], map_profile_row)
            .optional()
            .map_err(Into::into)
    }

    pub fn get_by_id(&self, id: &str) -> Result<Option<ConnectionProfile>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            r#"
            SELECT
                c.id, c.alias, c.name, c.kind, c.env, c.mcp_policy,
                c.host, c.port, c.username, c.database_name, c.use_tls,
                c.ssh_auth_kind, c.ssh_key_path, c.ssh_exec_mode, c.jump_host_alias,
                c.tags_json, c.notes, c.last_latency_ms, c.last_checked_at,
                c.created_at, c.updated_at,
                EXISTS(SELECT 1 FROM secrets s WHERE s.connection_id = c.id AND s.secret_kind = 'password') AS has_password,
                EXISTS(SELECT 1 FROM secrets s WHERE s.connection_id = c.id AND s.secret_kind = 'passphrase') AS has_passphrase,
                EXISTS(SELECT 1 FROM secrets s WHERE s.connection_id = c.id AND s.secret_kind = 'inline_key') AS has_inline_key,
                c.favorite
            FROM connections c
            WHERE c.id = ?1
            "#,
        )?;
        stmt.query_row([id], map_profile_row)
            .optional()
            .map_err(Into::into)
    }

    pub fn upsert_connection(
        &self,
        mut profile: ConnectionProfile,
        secrets: Option<ConnectionSecretInput>,
    ) -> Result<ConnectionProfile> {
        let alias = profile.alias.trim().to_string();
        if alias.is_empty() {
            bail!("Connection alias cannot be empty");
        }
        profile.alias = alias;
        if profile.name.trim().is_empty() {
            profile.name = profile.alias.clone();
        }

        let now = Utc::now().to_rfc3339();
        if profile.id.trim().is_empty() {
            profile.id = Uuid::new_v4().to_string();
            profile.created_at = now.clone();
        } else if profile.created_at.trim().is_empty() {
            profile.created_at = now.clone();
        }
        profile.updated_at = now.clone();

        let tags_json = serde_json::to_string(&profile.tags)?;
        let mut conn = self.conn()?;
        let tx = conn.transaction()?;

        tx.execute(
            r#"
            INSERT INTO connections (
                id, alias, name, kind, env, mcp_policy,
                host, port, username, database_name, use_tls,
                ssh_auth_kind, ssh_key_path, ssh_exec_mode, jump_host_alias,
                tags_json, notes, last_latency_ms, last_checked_at,
                created_at, updated_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6,
                ?7, ?8, ?9, ?10, ?11,
                ?12, ?13, ?14, ?15,
                ?16, ?17, ?18, ?19,
                ?20, ?21
            )
            ON CONFLICT(id) DO UPDATE SET
                alias = excluded.alias,
                name = excluded.name,
                kind = excluded.kind,
                env = excluded.env,
                mcp_policy = excluded.mcp_policy,
                host = excluded.host,
                port = excluded.port,
                username = excluded.username,
                database_name = excluded.database_name,
                use_tls = excluded.use_tls,
                ssh_auth_kind = excluded.ssh_auth_kind,
                ssh_key_path = excluded.ssh_key_path,
                ssh_exec_mode = excluded.ssh_exec_mode,
                jump_host_alias = excluded.jump_host_alias,
                tags_json = excluded.tags_json,
                notes = excluded.notes,
                updated_at = excluded.updated_at
            "#,
            params![
                profile.id,
                profile.alias,
                profile.name,
                profile.kind.as_str(),
                profile.env.as_str(),
                profile.mcp_policy.as_str(),
                profile.host,
                profile.port as i64,
                profile.username,
                profile.database,
                if profile.use_tls { 1 } else { 0 },
                profile.ssh_auth_kind.as_str(),
                profile.ssh_key_path,
                profile.ssh_exec_mode.as_str(),
                profile.jump_host_alias,
                tags_json,
                profile.notes,
                profile.last_latency_ms.map(|v| v as i64),
                profile.last_checked_at,
                profile.created_at,
                profile.updated_at,
            ],
        )?;

        if let Some(sec) = secrets {
            if let Some(pw) = sec.password {
                upsert_secret_tx(&tx, &profile.id, "password", &pw, &now)?;
            }
            if let Some(pp) = sec.passphrase {
                upsert_secret_tx(&tx, &profile.id, "passphrase", &pp, &now)?;
            }
            if let Some(key) = sec.inline_private_key {
                upsert_secret_tx(&tx, &profile.id, "inline_key", &key, &now)?;
            }
        }

        tx.commit()?;
        self.get_by_id(&profile.id)?
            .context("Inserted connection disappeared")
    }

    pub fn toggle_favorite(&self, id: &str) -> Result<bool> {
        let conn = self.conn()?;
        let cur: i64 = conn
            .query_row("SELECT favorite FROM connections WHERE id = ?1", [id], |r| r.get(0))
            .unwrap_or(0);
        let next = if cur == 0 { 1 } else { 0 };
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "UPDATE connections SET favorite = ?1, updated_at = ?2 WHERE id = ?3",
            params![next, now, id],
        )?;
        Ok(next != 0)
    }

    pub fn update_mcp_policy(&self, id: &str, policy: McpPolicy) -> Result<()> {
        let conn = self.conn()?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "UPDATE connections SET mcp_policy = ?1, updated_at = ?2 WHERE id = ?3",
            params![policy.as_str(), now, id],
        )?;
        Ok(())
    }

    pub fn update_latency(&self, id: &str, latency_ms: Option<u64>) -> Result<()> {
        let conn = self.conn()?;
        let now = Utc::now().to_rfc3339();
        conn.execute(
            "UPDATE connections SET last_latency_ms = ?1, last_checked_at = ?2 WHERE id = ?3",
            params![latency_ms.map(|v| v as i64), now, id],
        )?;
        Ok(())
    }

    pub fn delete_connection(&self, id: &str) -> Result<bool> {
        let conn = self.conn()?;
        let n = conn.execute("DELETE FROM connections WHERE id = ?1", [id])?;
        Ok(n > 0)
    }

    pub fn get_secrets(&self, connection_id: &str) -> Result<ResolvedSecrets> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT secret_kind, ciphertext FROM secrets WHERE connection_id = ?1",
        )?;
        let rows = stmt.query_map([connection_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut resolved = ResolvedSecrets::default();
        for row in rows {
            let (kind, ct) = row?;
            let plain = dpapi::unprotect_string(&ct)?;
            match kind.as_str() {
                "password" => resolved.password = Some(plain),
                "passphrase" => resolved.passphrase = Some(plain),
                "inline_key" => resolved.inline_private_key = Some(plain),
                _ => {}
            }
        }
        Ok(resolved)
    }

    pub fn record_audit(&self, rec: &NewAuditRecord) -> Result<i64> {
        let conn = self.conn()?;
        let ts = Utc::now().to_rfc3339();
        conn.execute(
            r#"
            INSERT INTO audit_logs (
                timestamp, source, tool, alias, action_summary,
                risk_level, decision, elapsed_ms, rows_or_bytes, error_message
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
            "#,
            params![
                ts,
                rec.source,
                rec.tool,
                rec.alias,
                rec.action_summary,
                rec.risk_level,
                rec.decision,
                rec.elapsed_ms as i64,
                rec.rows_or_bytes.map(|v| v as i64),
                rec.error_message,
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn list_audits(&self, limit: usize, alias_filter: Option<&str>) -> Result<Vec<AuditRecord>> {
        let conn = self.conn()?;
        let limit_i64 = (limit.clamp(1, 500)) as i64;
        let mut items = Vec::new();
        if let Some(alias) = alias_filter.filter(|s| !s.trim().is_empty()) {
            let mut stmt = conn.prepare(
                r#"
                SELECT id, timestamp, source, tool, alias, action_summary,
                       risk_level, decision, elapsed_ms, rows_or_bytes, error_message
                FROM audit_logs
                WHERE alias = ?1
                ORDER BY id DESC
                LIMIT ?2
                "#,
            )?;
            let rows = stmt.query_map(params![alias, limit_i64], map_audit_row)?;
            for row in rows {
                items.push(row?);
            }
        } else {
            let mut stmt = conn.prepare(
                r#"
                SELECT id, timestamp, source, tool, alias, action_summary,
                       risk_level, decision, elapsed_ms, rows_or_bytes, error_message
                FROM audit_logs
                ORDER BY id DESC
                LIMIT ?1
                "#,
            )?;
            let rows = stmt.query_map(params![limit_i64], map_audit_row)?;
            for row in rows {
                items.push(row?);
            }
        }
        Ok(items)
    }

    pub fn record_query_history(
        &self,
        alias: &str,
        query_text: &str,
        elapsed_ms: u64,
        row_count: Option<u64>,
        succeeded: bool,
    ) -> Result<()> {
        let conn = self.conn()?;
        let ts = Utc::now().to_rfc3339();
        conn.execute(
            r#"
            INSERT INTO query_history (alias, query_text, elapsed_ms, row_count, succeeded, executed_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6)
            "#,
            params![
                alias,
                query_text,
                elapsed_ms as i64,
                row_count.map(|v| v as i64),
                if succeeded { 1 } else { 0 },
                ts,
            ],
        )?;
        Ok(())
    }

    pub fn list_query_history(&self, alias: Option<&str>, limit: usize) -> Result<Vec<QueryHistoryItem>> {
        let conn = self.conn()?;
        let limit_i64 = (limit.clamp(1, 200)) as i64;
        let mut out = Vec::new();
        if let Some(a) = alias.filter(|s| !s.is_empty()) {
            let mut stmt = conn.prepare(
                "SELECT id, alias, query_text, elapsed_ms, row_count, succeeded, executed_at FROM query_history WHERE alias = ?1 ORDER BY id DESC LIMIT ?2",
            )?;
            for row in stmt.query_map(params![a, limit_i64], map_history_row)? {
                out.push(row?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, alias, query_text, elapsed_ms, row_count, succeeded, executed_at FROM query_history ORDER BY id DESC LIMIT ?1",
            )?;
            for row in stmt.query_map(params![limit_i64], map_history_row)? {
                out.push(row?);
            }
        }
        Ok(out)
    }

    pub fn get_settings(&self) -> Result<AppSettings> {
        let conn = self.conn()?;
        let val: Option<String> = conn
            .query_row(
                "SELECT value_json FROM settings WHERE key = 'app_settings'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        match val {
            Some(json) => Ok(serde_json::from_str(&json).unwrap_or_default()),
            None => Ok(AppSettings::default()),
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<()> {
        let conn = self.conn()?;
        let json = serde_json::to_string(settings)?;
        conn.execute(
            "INSERT INTO settings (key, value_json) VALUES ('app_settings', ?1) ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
            [json],
        )?;
        Ok(())
    }
}

fn upsert_secret_tx(
    tx: &rusqlite::Transaction<'_>,
    connection_id: &str,
    secret_kind: &str,
    plaintext: &str,
    now: &str,
) -> Result<()> {
    if plaintext.is_empty() {
        tx.execute(
            "DELETE FROM secrets WHERE connection_id = ?1 AND secret_kind = ?2",
            params![connection_id, secret_kind],
        )?;
        return Ok(());
    }
    let ciphertext = dpapi::protect_string(plaintext)?;
    tx.execute(
        r#"
        INSERT INTO secrets (connection_id, secret_kind, ciphertext, updated_at)
        VALUES (?1, ?2, ?3, ?4)
        ON CONFLICT(connection_id, secret_kind) DO UPDATE SET
            ciphertext = excluded.ciphertext,
            updated_at = excluded.updated_at
        "#,
        params![connection_id, secret_kind, ciphertext, now],
    )?;
    Ok(())
}

fn map_profile_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ConnectionProfile> {
    let kind_s: String = row.get(3)?;
    let env_s: String = row.get(4)?;
    let policy_s: String = row.get(5)?;
    let auth_s: String = row.get(11)?;
    let exec_s: String = row.get(13)?;
    let tags_json: String = row.get(15)?;
    let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();

    Ok(ConnectionProfile {
        id: row.get(0)?,
        alias: row.get(1)?,
        name: row.get(2)?,
        kind: ConnectionKind::from_str_lossy(&kind_s),
        env: EnvTag::from_str_lossy(&env_s),
        mcp_policy: McpPolicy::from_str_lossy(&policy_s),
        host: row.get(6)?,
        port: row.get::<_, i64>(7)? as u16,
        username: row.get(8)?,
        database: row.get(9)?,
        use_tls: row.get::<_, i64>(10)? != 0,
        ssh_auth_kind: SshAuthKind::from_str_lossy(&auth_s),
        ssh_key_path: row.get(12)?,
        ssh_exec_mode: SshExecMode::from_str_lossy(&exec_s),
        jump_host_alias: row.get(14)?,
        tags,
        notes: row.get(16)?,
        last_latency_ms: row.get::<_, Option<i64>>(17)?.map(|v| v as u64),
        last_checked_at: row.get(18)?,
        created_at: row.get(19)?,
        updated_at: row.get(20)?,
        has_password: row.get::<_, i64>(21)? != 0,
        has_passphrase: row.get::<_, i64>(22)? != 0,
        has_inline_key: row.get::<_, i64>(23)? != 0,
        favorite: row.get::<_, i64>(24).unwrap_or(0) != 0,
    })
}

fn map_audit_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<AuditRecord> {
    Ok(AuditRecord {
        id: row.get(0)?,
        timestamp: row.get(1)?,
        source: row.get(2)?,
        tool: row.get(3)?,
        alias: row.get(4)?,
        action_summary: row.get(5)?,
        risk_level: row.get(6)?,
        decision: row.get(7)?,
        elapsed_ms: row.get::<_, i64>(8)? as u64,
        rows_or_bytes: row.get::<_, Option<i64>>(9)?.map(|v| v as u64),
        error_message: row.get(10)?,
    })
}

fn map_history_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<QueryHistoryItem> {
    Ok(QueryHistoryItem {
        id: row.get(0)?,
        alias: row.get(1)?,
        query_text: row.get(2)?,
        elapsed_ms: row.get::<_, i64>(3)? as u64,
        row_count: row.get::<_, Option<i64>>(4)?.map(|v| v as u64),
        succeeded: row.get::<_, i64>(5)? != 0,
        executed_at: row.get(6)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vault_crud_and_secret_roundtrip() {
        let tmp = std::env::temp_dir().join(format!("keystone_test_{}.db", Uuid::new_v4()));
        let store = VaultStore::open(&tmp).expect("open");

        let profile = ConnectionProfile {
            id: String::new(),
            alias: "local-mysql".into(),
            name: "Local MySQL".into(),
            kind: ConnectionKind::MySql,
            env: EnvTag::Dev,
            mcp_policy: McpPolicy::ReadOnly,
            host: "127.0.0.1".into(),
            port: 3306,
            username: "root".into(),
            database: Some("app_db".into()),
            use_tls: false,
            ssh_auth_kind: SshAuthKind::Password,
            ssh_key_path: None,
            ssh_exec_mode: SshExecMode::Auto,
            jump_host_alias: None,
            tags: vec!["dev".into()],
            notes: "test".into(),
            favorite: false,
            has_password: false,
            has_passphrase: false,
            has_inline_key: false,
            last_latency_ms: None,
            last_checked_at: None,
            created_at: String::new(),
            updated_at: String::new(),
        };

        let saved = store
            .upsert_connection(
                profile,
                Some(ConnectionSecretInput {
                    password: Some("my_secret_pw".into()),
                    ..Default::default()
                }),
            )
            .expect("upsert");

        assert!(saved.has_password);
        let secrets = store.get_secrets(&saved.id).expect("secrets");
        assert_eq!(secrets.password.as_deref(), Some("my_secret_pw"));

        let list = store.list_connections().expect("list");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].alias, "local-mysql");

        let _ = std::fs::remove_file(&tmp);
    }
}
