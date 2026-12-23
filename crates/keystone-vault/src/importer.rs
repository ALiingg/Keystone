use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportSource {
    SshConfig,
    AiSsh,
    ServerUse,
}

impl ImportSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::SshConfig => "~/.ssh/config",
            Self::AiSsh => "~/.ai-ssh/hosts.json",
            Self::ServerUse => "~/.server-use/servers.yaml",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportCandidate {
    pub source: ImportSource,
    pub alias: String,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub ssh_auth_kind: SshAuthKind,
    pub ssh_key_path: Option<String>,
    pub ssh_exec_mode: SshExecMode,
    pub jump_host_alias: Option<String>,
    pub tags: Vec<String>,
    pub notes: String,
}

impl ImportCandidate {
    pub fn into_profile(self) -> ConnectionProfile {
        let env = if self.alias.to_ascii_lowercase().contains("prod")
            || self.alias.to_ascii_lowercase().contains("sg-jump")
            || self.tags.iter().any(|t| t.eq_ignore_ascii_case("prod"))
        {
            EnvTag::Prod
        } else {
            EnvTag::Dev
        };

        ConnectionProfile {
            id: String::new(),
            alias: self.alias.clone(),
            name: self.alias,
            kind: ConnectionKind::Ssh,
            env,
            mcp_policy: McpPolicy::ReadOnly,
            host: self.host,
            port: self.port,
            username: self.username,
            database: None,
            use_tls: false,
            ssh_auth_kind: self.ssh_auth_kind,
            ssh_key_path: self.ssh_key_path,
            ssh_exec_mode: self.ssh_exec_mode,
            jump_host_alias: self.jump_host_alias,
            tags: self.tags,
            notes: self.notes,
            favorite: false,
            has_password: false,
            has_passphrase: false,
            has_inline_key: false,
            last_latency_ms: None,
            last_checked_at: None,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }
}

fn user_home_dir() -> Option<PathBuf> {
    std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .ok()
        .map(PathBuf::from)
}

/// Read-only discovery of local SSH configurations from ~/.ssh/config,
/// ~/.ai-ssh/hosts.json, and ~/.server-use/servers.yaml.
pub fn scan_local_configs() -> Vec<ImportCandidate> {
    let Some(home) = user_home_dir() else {
        return Vec::new();
    };
    let mut results = Vec::new();
    results.extend(parse_ssh_config_file(&home.join(".ssh").join("config")));
    results.extend(parse_ai_ssh_file(&home.join(".ai-ssh").join("hosts.json")));
    results.extend(parse_server_use_file(
        &home.join(".server-use").join("servers.yaml"),
    ));
    results
}

pub fn parse_ssh_config_file(path: &Path) -> Vec<ImportCandidate> {
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    parse_ssh_config_str(&content)
}

pub fn parse_ssh_config_str(content: &str) -> Vec<ImportCandidate> {
    let mut results = Vec::new();
    let mut current_aliases: Vec<String> = Vec::new();
    let mut host = String::new();
    let mut port: u16 = 22;
    let mut user = String::new();
    let mut identity: Option<String> = None;
    let mut proxy_jump: Option<String> = None;

    let flush = |results: &mut Vec<ImportCandidate>,
                 aliases: &mut Vec<String>,
                 host: &mut String,
                 port: &mut u16,
                 user: &mut String,
                 identity: &mut Option<String>,
                 proxy_jump: &mut Option<String>| {
        for alias in aliases.drain(..) {
            if alias.contains('*') || alias.contains('?') || alias.starts_with('!') {
                continue;
            }
            let target_host = if host.is_empty() {
                alias.clone()
            } else {
                host.clone()
            };
            let auth_kind = if identity.is_some() {
                SshAuthKind::PrivateKeyFile
            } else {
                SshAuthKind::Password
            };
            results.push(ImportCandidate {
                source: ImportSource::SshConfig,
                alias,
                host: target_host,
                port: *port,
                username: if user.is_empty() {
                    "root".to_string()
                } else {
                    user.clone()
                },
                ssh_auth_kind: auth_kind,
                ssh_key_path: identity.clone(),
                ssh_exec_mode: SshExecMode::Auto,
                jump_host_alias: proxy_jump.clone(),
                tags: vec!["ssh-config".to_string()],
                notes: "Imported from ~/.ssh/config".to_string(),
            });
        }
        host.clear();
        *port = 22;
        user.clear();
        *identity = None;
        *proxy_jump = None;
    };

    for raw_line in content.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else { continue };
        let rest: Vec<&str> = parts.collect();
        if rest.is_empty() {
            continue;
        }
        match key.to_ascii_lowercase().as_str() {
            "host" => {
                flush(
                    &mut results,
                    &mut current_aliases,
                    &mut host,
                    &mut port,
                    &mut user,
                    &mut identity,
                    &mut proxy_jump,
                );
                current_aliases = rest.into_iter().map(|s| s.to_string()).collect();
            }
            "hostname" => host = rest[0].to_string(),
            "user" => user = rest[0].to_string(),
            "port" => {
                if let Ok(p) = rest[0].parse::<u16>() {
                    port = p;
                }
            }
            "identityfile" => identity = Some(expand_tilde(&rest.join(" "))),
            "proxyjump" => proxy_jump = Some(rest[0].to_string()),
            _ => {}
        }
    }
    flush(
        &mut results,
        &mut current_aliases,
        &mut host,
        &mut port,
        &mut user,
        &mut identity,
        &mut proxy_jump,
    );
    results
}

#[derive(Deserialize)]
struct AiSshRoot {
    #[serde(default)]
    hosts: HashMap<String, AiSshEntry>,
}

#[derive(Deserialize)]
struct AiSshEntry {
    hostname: String,
    #[serde(default)]
    user: String,
    #[serde(default = "default_ssh_port")]
    port: u16,
}

fn default_ssh_port() -> u16 {
    22
}

pub fn parse_ai_ssh_file(path: &Path) -> Vec<ImportCandidate> {
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(root) = serde_json::from_str::<AiSshRoot>(&content) else {
        return Vec::new();
    };
    let mut out: Vec<ImportCandidate> = root
        .hosts
        .into_iter()
        .map(|(alias, e)| ImportCandidate {
            source: ImportSource::AiSsh,
            alias,
            host: e.hostname,
            port: e.port,
            username: if e.user.is_empty() {
                "root".to_string()
            } else {
                e.user
            },
            ssh_auth_kind: SshAuthKind::Password,
            ssh_key_path: None,
            // aissh hosts often sit behind bastion gateways needing PTY shell compatibility
            ssh_exec_mode: SshExecMode::Auto,
            jump_host_alias: None,
            tags: vec!["ai-ssh".to_string()],
            notes: "Imported from ~/.ai-ssh/hosts.json (passwords stay in OS store; enter password in Keystone if needed)".to_string(),
        })
        .collect();
    out.sort_by(|a, b| a.alias.cmp(&b.alias));
    out
}

pub fn parse_server_use_file(path: &Path) -> Vec<ImportCandidate> {
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(val) = serde_yaml::from_str::<serde_yaml::Value>(&content) else {
        return Vec::new();
    };

    let map = val
        .get("servers")
        .and_then(|v| v.as_mapping())
        .or_else(|| val.as_mapping());
    let Some(map) = map else {
        return Vec::new();
    };

    let default_key = user_home_dir()
        .map(|h| h.join(".server-use").join("id_ed25519"))
        .filter(|p| p.exists())
        .map(|p| p.to_string_lossy().to_string());

    let mut out = Vec::new();
    for (k, v) in map {
        let Some(alias) = k.as_str() else { continue };
        let Some(entry) = v.as_mapping() else { continue };
        let Some(host) = entry.get("host").and_then(|x| x.as_str()) else {
            continue;
        };
        let port = entry
            .get("port")
            .and_then(|x| x.as_u64())
            .unwrap_or(22) as u16;
        let user = entry
            .get("user")
            .and_then(|x| x.as_str())
            .unwrap_or("root")
            .to_string();
        let auth_raw = entry
            .get("auth")
            .and_then(|x| x.as_str())
            .unwrap_or("key");
        let (auth_kind, key_path) = if auth_raw.eq_ignore_ascii_case("password") {
            (SshAuthKind::Password, None)
        } else {
            (SshAuthKind::PrivateKeyFile, default_key.clone())
        };
        let mut tags = vec!["server-use".to_string()];
        if let Some(arr) = entry.get("tags").and_then(|x| x.as_sequence()) {
            for t in arr {
                if let Some(ts) = t.as_str() {
                    tags.push(ts.to_string());
                }
            }
        }
        let note = entry
            .get("note")
            .and_then(|x| x.as_str())
            .unwrap_or("Imported from ~/.server-use/servers.yaml")
            .to_string();

        out.push(ImportCandidate {
            source: ImportSource::ServerUse,
            alias: alias.to_string(),
            host: host.to_string(),
            port,
            username: user,
            ssh_auth_kind: auth_kind,
            ssh_key_path: key_path,
            ssh_exec_mode: SshExecMode::Auto,
            jump_host_alias: None,
            tags,
            notes: note,
        });
    }
    out.sort_by(|a, b| a.alias.cmp(&b.alias));
    out
}

fn expand_tilde(path: &str) -> String {
    let trimmed = path.trim().trim_matches('"');
    if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
        if let Some(home) = user_home_dir() {
            return home.join(rest).to_string_lossy().to_string();
        }
    }
    trimmed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ssh_config_entries() {
        let sample = r#"
Host *
  ServerAliveInterval 60

Host prod-bastion
  HostName 10.0.0.10
  User ops
  Port 2222
  IdentityFile ~/.ssh/id_ed25519
"#;
        let items = parse_ssh_config_str(sample);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].alias, "prod-bastion");
        assert_eq!(items[0].host, "10.0.0.10");
        assert_eq!(items[0].port, 2222);
        assert_eq!(items[0].username, "ops");
        assert_eq!(items[0].ssh_auth_kind, SshAuthKind::PrivateKeyFile);
    }
}
