use std::sync::LazyLock;

use keystone_vault::{ConnectionKind, McpPolicy};
use regex::Regex;
use serde::{Deserialize, Serialize};
use sqlparser::ast::{SetExpr, Statement};
use sqlparser::dialect::{GenericDialect, MySqlDialect, PostgreSqlDialect, SQLiteDialect};
use sqlparser::parser::Parser;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    ReadOnly,
    Write,
    HighRisk,
}

impl RiskLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadOnly => "read_only",
            Self::Write => "write",
            Self::HighRisk => "high_risk",
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::ReadOnly => "只读",
            Self::Write => "写入",
            Self::HighRisk => "高危",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Classification {
    pub risk: RiskLevel,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum PolicyVerdict {
    Allow,
    RequireApproval { risk: RiskLevel, reason: String },
    Deny { reason: String },
}

pub fn evaluate_policy(policy: McpPolicy, classification: &Classification) -> PolicyVerdict {
    match policy {
        McpPolicy::Disabled => PolicyVerdict::Deny {
            reason: "该连接已禁止 AI (MCP) 访问，请在 Keystone GUI 中调整 MCP 策略。".to_string(),
        },
        McpPolicy::ReadOnly => match classification.risk {
            RiskLevel::ReadOnly => PolicyVerdict::Allow,
            RiskLevel::Write | RiskLevel::HighRisk => PolicyVerdict::Deny {
                reason: format!(
                    "连接策略为「仅只读」，已拦截{}操作：{}。如需放行请在 Keystone GUI 将该连接调整为「写入需审批」。",
                    classification.risk.label_zh(),
                    classification.reason
                ),
            },
        },
        McpPolicy::ConfirmWrites => match classification.risk {
            RiskLevel::ReadOnly => PolicyVerdict::Allow,
            RiskLevel::Write | RiskLevel::HighRisk => PolicyVerdict::RequireApproval {
                risk: classification.risk,
                reason: classification.reason.clone(),
            },
        },
        McpPolicy::ConfirmHighRisk => match classification.risk {
            RiskLevel::ReadOnly | RiskLevel::Write => PolicyVerdict::Allow,
            RiskLevel::HighRisk => PolicyVerdict::RequireApproval {
                risk: RiskLevel::HighRisk,
                reason: classification.reason.clone(),
            },
        },
    }
}

pub fn classify_sql(sql: &str, kind: ConnectionKind) -> Classification {
    let trimmed = sql.trim();
    if trimmed.is_empty() {
        return Classification {
            risk: RiskLevel::ReadOnly,
            reason: "空语句".into(),
        };
    }

    let parsed = match kind {
        ConnectionKind::MySql => Parser::parse_sql(&MySqlDialect {}, trimmed),
        ConnectionKind::Postgres => Parser::parse_sql(&PostgreSqlDialect {}, trimmed),
        ConnectionKind::Sqlite => Parser::parse_sql(&SQLiteDialect {}, trimmed),
        _ => Parser::parse_sql(&GenericDialect {}, trimmed),
    };

    match parsed {
        Ok(stmts) if !stmts.is_empty() => {
            let mut max_risk = RiskLevel::ReadOnly;
            let mut reasons = Vec::new();
            for stmt in &stmts {
                let c = classify_sql_statement(stmt);
                if c.risk > max_risk {
                    max_risk = c.risk;
                }
                if c.risk != RiskLevel::ReadOnly {
                    reasons.push(c.reason);
                }
            }
            if stmts.len() > 1 && max_risk == RiskLevel::ReadOnly {
                return Classification {
                    risk: RiskLevel::ReadOnly,
                    reason: format!("多条只读 SQL ({} 条)", stmts.len()),
                };
            }
            let reason = if reasons.is_empty() {
                "只读查询 (SELECT / SHOW / EXPLAIN / DESCRIBE)".into()
            } else {
                reasons.join("; ")
            };
            Classification {
                risk: max_risk,
                reason,
            }
        }
        _ => classify_sql_fallback(trimmed),
    }
}

fn classify_sql_statement(stmt: &Statement) -> Classification {
    match stmt {
        Statement::Query(q) => {
            // Ensure SELECT ... INTO is not treated as read-only
            if let SetExpr::Select(sel) = q.body.as_ref() {
                if sel.into.is_some() {
                    return Classification {
                        risk: RiskLevel::Write,
                        reason: "SELECT INTO 写入新表".into(),
                    };
                }
            }
            Classification {
                risk: RiskLevel::ReadOnly,
                reason: "SELECT 只读查询".into(),
            }
        }
        Statement::Explain { analyze, .. } => {
            if *analyze {
                Classification {
                    risk: RiskLevel::Write,
                    reason: "EXPLAIN ANALYZE 实际执行计划可能产生副作用".into(),
                }
            } else {
                Classification {
                    risk: RiskLevel::ReadOnly,
                    reason: "EXPLAIN 只读执行计划".into(),
                }
            }
        }
        Statement::ExplainTable { .. }
        | Statement::ShowTables { .. }
        | Statement::ShowDatabases { .. }
        | Statement::ShowSchemas { .. }
        | Statement::ShowColumns { .. }
        | Statement::ShowCreate { .. }
        | Statement::ShowVariables { .. }
        | Statement::ShowStatus { .. }
        | Statement::ShowCollation { .. }
        | Statement::ShowFunctions { .. }
        | Statement::ShowViews { .. } => Classification {
            risk: RiskLevel::ReadOnly,
            reason: "SHOW / DESCRIBE 元数据只读查询".into(),
        },
        Statement::Insert(_) => Classification {
            risk: RiskLevel::Write,
            reason: "INSERT 数据写入".into(),
        },
        Statement::Update { selection, .. } => {
            if selection.is_none() {
                Classification {
                    risk: RiskLevel::HighRisk,
                    reason: "无 WHERE 条件的全表 UPDATE".into(),
                }
            } else {
                Classification {
                    risk: RiskLevel::Write,
                    reason: "带 WHERE 条件的 UPDATE".into(),
                }
            }
        }
        Statement::Delete(del) => {
            if del.selection.is_none() {
                Classification {
                    risk: RiskLevel::HighRisk,
                    reason: "无 WHERE 条件的全表 DELETE".into(),
                }
            } else {
                Classification {
                    risk: RiskLevel::Write,
                    reason: "带 WHERE 条件的 DELETE".into(),
                }
            }
        }
        Statement::Drop { .. } => Classification {
            risk: RiskLevel::HighRisk,
            reason: "DROP 破坏性结构删除".into(),
        },
        Statement::Truncate { .. } => Classification {
            risk: RiskLevel::HighRisk,
            reason: "TRUNCATE 清空整表数据".into(),
        },
        Statement::AlterTable { .. }
        | Statement::AlterIndex { .. }
        | Statement::AlterView { .. }
        | Statement::AlterRole { .. } => Classification {
            risk: RiskLevel::HighRisk,
            reason: "ALTER 表结构或权限变更".into(),
        },
        Statement::CreateTable(_)
        | Statement::CreateDatabase { .. }
        | Statement::CreateIndex(_)
        | Statement::CreateView { .. } => Classification {
            risk: RiskLevel::HighRisk,
            reason: "CREATE DDL 结构变更".into(),
        },
        Statement::Grant { .. } | Statement::Revoke { .. } => Classification {
            risk: RiskLevel::HighRisk,
            reason: "GRANT / REVOKE 权限变更".into(),
        },
        Statement::Kill { .. } => Classification {
            risk: RiskLevel::HighRisk,
            reason: "KILL 终止数据库会话".into(),
        },
        Statement::Pragma { value, .. } => {
            if value.is_none() {
                Classification {
                    risk: RiskLevel::ReadOnly,
                    reason: "SQLite 只读 PRAGMA".into(),
                }
            } else {
                Classification {
                    risk: RiskLevel::Write,
                    reason: "SQLite PRAGMA 修改配置".into(),
                }
            }
        }
        _ => Classification {
            risk: RiskLevel::HighRisk,
            reason: format!("未归类的 SQL 语句类型 ({stmt:?})，默认按高危拦截"),
        },
    }
}

fn classify_sql_fallback(sql: &str) -> Classification {
    let upper = sql.trim_start().to_ascii_uppercase();
    // Safe read-only vendor queries that sqlparser occasionally rejects
    let safe_prefixes = [
        "SHOW ",
        "DESCRIBE ",
        "DESC ",
        "EXPLAIN ",
        "PRAGMA TABLE_INFO",
        "PRAGMA INDEX_LIST",
        "PRAGMA DATABASE_LIST",
    ];
    if !upper.contains(';')
        && safe_prefixes.iter().any(|p| upper.starts_with(p))
        && !upper.starts_with("EXPLAIN ANALYZE")
    {
        return Classification {
            risk: RiskLevel::ReadOnly,
            reason: "只读元数据指令".into(),
        };
    }
    Classification {
        risk: RiskLevel::HighRisk,
        reason: "SQL 无法安全解析为已知只读语句，按高危处理".into(),
    }
}

pub fn classify_redis(args: &[String]) -> Classification {
    let Some(cmd) = args.first() else {
        return Classification {
            risk: RiskLevel::ReadOnly,
            reason: "空 Redis 命令".into(),
        };
    };
    let upper = cmd.to_ascii_uppercase();
    let sub = args.get(1).map(|s| s.to_ascii_uppercase());

    match upper.as_str() {
        "PING" | "ECHO" | "GET" | "MGET" | "STRLEN" | "GETRANGE" | "EXISTS" | "TYPE" | "TTL"
        | "PTTL" | "EXPIRETIME" | "SCAN" | "HGET" | "HMGET" | "HGETALL" | "HKEYS" | "HVALS"
        | "HLEN" | "HEXISTS" | "HSCAN" | "LRANGE" | "LLEN" | "LINDEX" | "SMEMBERS" | "SCARD"
        | "SISMEMBER" | "SSCAN" | "ZRANGE" | "ZREVRANGE" | "ZCARD" | "ZSCORE" | "ZRANK"
        | "ZSCAN" | "ZCOUNT" | "INFO" | "DBSIZE" | "TIME" | "XLEN" | "XRANGE" | "XREVRANGE"
        | "XINFO" | "OBJECT" | "RANDOMKEY" => Classification {
            risk: RiskLevel::ReadOnly,
            reason: format!("Redis 只读命令 {upper}"),
        },
        "CONFIG" if sub.as_deref() == Some("GET") => Classification {
            risk: RiskLevel::ReadOnly,
            reason: "Redis CONFIG GET 只读".into(),
        },
        "CLIENT" if matches!(sub.as_deref(), Some("LIST" | "INFO" | "GETNAME")) => Classification {
            risk: RiskLevel::ReadOnly,
            reason: "Redis CLIENT 只读信息".into(),
        },
        "SLOWLOG" if matches!(sub.as_deref(), Some("GET" | "LEN")) => Classification {
            risk: RiskLevel::ReadOnly,
            reason: "Redis SLOWLOG 只读".into(),
        },
        "MEMORY" if matches!(sub.as_deref(), Some("USAGE" | "STATS" | "DOCTOR")) => {
            Classification {
                risk: RiskLevel::ReadOnly,
                reason: "Redis MEMORY 只读诊断".into(),
            }
        }
        "FLUSHDB" | "FLUSHALL" | "SHUTDOWN" | "DEBUG" | "SLAVEOF" | "REPLICAOF" | "CONFIG"
        | "ACL" | "EVAL" | "EVALSHA" | "SCRIPT" | "MIGRATE" | "RESTORE" | "SAVE" | "BGSAVE"
        | "FAILOVER" | "CLUSTER" | "MODULE" | "KEYS" => Classification {
            risk: RiskLevel::HighRisk,
            reason: format!("Redis 高危/阻塞管理命令 {upper}"),
        },
        _ => Classification {
            risk: RiskLevel::Write,
            reason: format!("Redis 写入/状态变更命令 {upper}"),
        },
    }
}

static HIGH_RISK_SHELL_PATTERNS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    vec![
        (Regex::new(r"(?i)\brm\s+-[a-z]*r[a-z]*f|\brm\s+-[a-z]*f[a-z]*r|\brm\s+-rf\b").unwrap(), "递归强制删除 (rm -rf)"),
        (Regex::new(r"(?i)\b(mkfs|fdisk|parted|wipefs)\b").unwrap(), "磁盘格式化/分区操作"),
        (Regex::new(r"(?i)\bdd\s+if=").unwrap(), "底层块设备写入 (dd)"),
        (Regex::new(r"(?i)\b(reboot|shutdown|poweroff|halt|init\s+[06])\b").unwrap(), "主机关机或重启"),
        (Regex::new(r"(?i)\b(kill\s+-9|killall|pkill)\b").unwrap(), "强制终止进程"),
        (Regex::new(r"(?i)\bsystemctl\s+(stop|disable|mask|restart|daemon-reload)\b").unwrap(), "变更系统服务状态"),
        (Regex::new(r"(?i)\bdocker\s+(rm|rmi|stop|kill|system\s+prune|volume\s+rm)\b").unwrap(), "删除或停止 Docker 容器/卷"),
        (Regex::new(r"(?i)\bkubectl\s+(delete|drain|cordon|replace|patch|scale|apply|edit|rollout\s+restart)\b").unwrap(), "变更 Kubernetes 资源"),
        (Regex::new(r"(?i)\b(chmod\s+-R|chown\s+-R|passwd|userdel|usermod|visudo)\b").unwrap(), "系统权限或账号修改"),
        (Regex::new(r"(?i)\biptables\s+(-F|--flush|-D|-A|-I)\b").unwrap(), "修改防火墙规则"),
        (Regex::new(r"(?i)(curl|wget)[^|]*\|\s*(ba)?sh\b").unwrap(), "远程脚本管道执行"),
    ]
});

const READONLY_SHELL_BINS: &[&str] = &[
    "ls", "ll", "dir", "pwd", "whoami", "id", "hostname", "uname", "uptime", "date", "df", "du",
    "free", "ps", "ss", "netstat", "cat", "head", "tail", "grep", "egrep", "fgrep", "rg", "wc",
    "sort", "uniq", "cut", "tr", "stat", "file", "which", "whereis", "lsblk", "lscpu", "lsmem",
    "dmesg", "journalctl", "last", "w", "who", "nproc", "arch", "readlink", "realpath", "basename",
    "dirname", "awk",
];

pub fn classify_shell(command: &str) -> Classification {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return Classification {
            risk: RiskLevel::ReadOnly,
            reason: "空命令".into(),
        };
    }

    for (re, desc) in HIGH_RISK_SHELL_PATTERNS.iter() {
        if re.is_match(trimmed) {
            return Classification {
                risk: RiskLevel::HighRisk,
                reason: format!("高危命令：{desc}"),
            };
        }
    }

    // Disallow redirections, command substitution, subshells, or chained mutations in read-only mode
    if trimmed.contains('>')
        || trimmed.contains("$(")
        || trimmed.contains('`')
        || trimmed.contains("&&")
        || trimmed.contains("||")
        || trimmed.contains(';')
        || trimmed.contains('\n')
    {
        return Classification {
            risk: RiskLevel::Write,
            reason: "包含重定向、命令替换或复合命令链，不视为纯只读巡检".into(),
        };
    }

    // Check every pipeline segment
    let segments: Vec<&str> = trimmed.split('|').map(|s| s.trim()).collect();
    let mut all_readonly = true;
    for seg in &segments {
        if seg.is_empty() {
            all_readonly = false;
            break;
        }
        let tokens: Vec<&str> = seg.split_whitespace().collect();
        let Some(&bin) = tokens.first() else {
            all_readonly = false;
            break;
        };
        let bin_name = bin.rsplit('/').next().unwrap_or(bin);

        let seg_readonly = if READONLY_SHELL_BINS.contains(&bin_name) {
            true
        } else {
            match (bin_name, tokens.get(1).copied()) {
                ("systemctl", Some("status" | "is-active" | "is-enabled" | "list-units" | "list-timers")) => true,
                ("docker", Some("ps" | "images" | "logs" | "inspect" | "stats" | "version" | "info")) => true,
                ("kubectl", Some("get" | "describe" | "logs" | "top" | "version" | "cluster-info")) => true,
                ("k3s", Some("crictl")) => matches!(tokens.get(2).copied(), Some("ps" | "images" | "pods" | "inspect" | "logs")),
                ("ip", Some("addr" | "a" | "route" | "r" | "link" | "neigh")) => true,
                ("find", _) => !seg.contains("-delete") && !seg.contains("-exec"),
                ("sed", _) => tokens.contains(&"-n") && !tokens.contains(&"-i"),
                ("top", _) => tokens.iter().any(|t| t.contains('b') && t.starts_with('-')),
                ("git", Some("status" | "log" | "diff" | "branch" | "rev-parse" | "show")) => true,
                _ => false,
            }
        };

        if !seg_readonly {
            all_readonly = false;
            break;
        }
    }

    if all_readonly {
        Classification {
            risk: RiskLevel::ReadOnly,
            reason: "只读系统巡检命令".into(),
        }
    } else {
        Classification {
            risk: RiskLevel::Write,
            reason: "非只读白名单命令，可能修改远端状态".into(),
        }
    }
}

static SECRET_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    vec![
        Regex::new(r"(?i)(password|passwd|pwd|secret|token|api[_-]?key|authorization)\s*[:=]\s*([^\s,;'\x22]+)").unwrap(),
        Regex::new(r"(?i)Bearer\s+[A-Za-z0-9\-._~+/]+=*").unwrap(),
        Regex::new(r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----").unwrap(),
    ]
});

/// Redact both known decrypted secret literals and common secret patterns from text/logs.
pub fn redact_secrets(input: &str, known_secrets: &[&str]) -> String {
    let mut out = input.to_string();
    for secret in known_secrets {
        if secret.len() >= 4 {
            out = out.replace(secret, "[REDACTED]");
        }
    }
    for (idx, re) in SECRET_PATTERNS.iter().enumerate() {
        out = match idx {
            0 => re.replace_all(&out, "$1=[REDACTED]").into_owned(),
            1 => re.replace_all(&out, "Bearer [REDACTED]").into_owned(),
            _ => re.replace_all(&out, "[REDACTED_PRIVATE_KEY]").into_owned(),
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sql_classification_covers_read_write_and_high_risk() {
        assert_eq!(
            classify_sql("SELECT id, name FROM users LIMIT 10", ConnectionKind::MySql).risk,
            RiskLevel::ReadOnly
        );
        assert_eq!(
            classify_sql("SHOW TABLES", ConnectionKind::MySql).risk,
            RiskLevel::ReadOnly
        );
        assert_eq!(
            classify_sql("UPDATE users SET active = 0 WHERE id = 42", ConnectionKind::MySql).risk,
            RiskLevel::Write
        );
        assert_eq!(
            classify_sql("DELETE FROM users", ConnectionKind::MySql).risk,
            RiskLevel::HighRisk
        );
        assert_eq!(
            classify_sql("DROP TABLE users", ConnectionKind::Postgres).risk,
            RiskLevel::HighRisk
        );
    }

    #[test]
    fn redis_and_shell_classification_works() {
        assert_eq!(
            classify_redis(&["GET".into(), "k1".into()]).risk,
            RiskLevel::ReadOnly
        );
        assert_eq!(
            classify_redis(&["SET".into(), "k1".into(), "v1".into()]).risk,
            RiskLevel::Write
        );
        assert_eq!(
            classify_redis(&["FLUSHALL".into()]).risk,
            RiskLevel::HighRisk
        );

        assert_eq!(
            classify_shell("df -h | grep /dev").risk,
            RiskLevel::ReadOnly
        );
        assert_eq!(
            classify_shell("kubectl get pods -A").risk,
            RiskLevel::ReadOnly
        );
        assert_eq!(
            classify_shell("rm -rf /tmp/test").risk,
            RiskLevel::HighRisk
        );
        assert_eq!(
            classify_shell("echo hi > /tmp/a").risk,
            RiskLevel::Write
        );
    }

    #[test]
    fn redacts_secrets_cleanly() {
        let s = redact_secrets(
            "mysql password=SuperSecret123 Bearer eyJhbGciOiJIUzI1NiJ9",
            &["SuperSecret123"],
        );
        assert!(!s.contains("SuperSecret123"));
        assert!(!s.contains("eyJhbGciOiJIUzI1NiJ9"));
    }
}
