use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::*;
use keystone_db::{
    QueryOptions, QueryResult, TableDescription, TableSummary, describe_table, execute_query,
    list_databases, list_tables, test_db_connection,
};
use keystone_ipc::{ApprovalBroker, ApprovalOutcome, ApprovalRequest, IpcUiSignal};
use keystone_ssh::{
    InteractiveSshSession, PtyEvent, SftpEntry, TunnelInfo, TunnelManager, sftp_list_dir,
    sftp_read_text, sftp_write_bytes, test_ssh_connection,
};
use keystone_vault::{
    AppSettings, AuditRecord, ConnectionKind, ConnectionProfile, ConnectionSecretInput, EnvTag,
    ImportCandidate, McpPolicy, NewAuditRecord, QueryHistoryItem, SshAuthKind, SshExecMode,
    ThemePreference, VaultStore, scan_local_configs,
};

use crate::motion::IconMotions;
use crate::terminal::TerminalScreen;
use crate::theme::{ArgusPalette, resolve_dark_mode};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NavTab {
    Overview,
    Connections,
    Database,
    SshTerminal,
    McpAudit,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SshSubTab {
    Terminal,
    Sftp,
    Tunnels,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum McpSnippetTarget {
    Antigravity,
    DeepSeekHarness,
    ClaudeCode,
    Codex,
}

pub struct ConnectionForm {
    pub open: bool,
    pub editing_id: Option<String>,
    pub kind: ConnectionKind,
    pub env: EnvTag,
    pub mcp_policy: McpPolicy,
    pub use_tls: bool,
    pub ssh_auth_kind: SshAuthKind,
    pub ssh_exec_mode: SshExecMode,
    pub alias: Entity<InputState>,
    pub name: Entity<InputState>,
    pub host: Entity<InputState>,
    pub port: Entity<InputState>,
    pub username: Entity<InputState>,
    pub database: Entity<InputState>,
    pub password: Entity<InputState>,
    pub key_path: Entity<InputState>,
    pub passphrase: Entity<InputState>,
    pub jump_host: Entity<InputState>,
    pub tags: Entity<InputState>,
    pub notes: Entity<InputState>,
}

pub struct KeystoneApp {
    pub vault: VaultStore,
    pub rt: Arc<tokio::runtime::Runtime>,
    pub tunnels: TunnelManager,
    pub broker: ApprovalBroker,
    pub ipc_port: Option<u16>,

    // Shell / Theme / Motion
    pub active_tab: NavTab,
    pub nav_expanded: bool,
    pub show_inspector: bool,
    pub is_dark: bool,
    pub reduce_motion: bool,
    pub icon_motions: IconMotions,
    pub page_seq: u64,
    pub inspector_seq: u64,
    pub form_seq: u64,
    pub import_seq: u64,
    pub banner_seq: u64,
    pub ssh_sub_seq: u64,
    pub db_result_seq: u64,
    pub settings: AppSettings,
    pub status_banner: Option<(String, bool)>,

    // Global Search
    pub global_search: Entity<InputState>,

    // Connections & Modals
    pub connections: Vec<ConnectionProfile>,
    pub selected_conn_id: Option<String>,
    pub kind_filter: Option<ConnectionKind>,
    pub testing_conn_id: Option<String>,
    pub form: ConnectionForm,

    // Local Importer Modal
    pub import_modal_open: bool,
    pub import_candidates: Vec<ImportCandidate>,
    pub import_selected: HashSet<usize>,

    // Database Studio
    pub db_selected_alias: Option<String>,
    pub db_databases: Vec<String>,
    pub db_selected_database: Option<String>,
    pub db_tables: Vec<TableSummary>,
    pub db_selected_table: Option<String>,
    pub db_table_desc: Option<TableDescription>,
    pub db_table_filter: Entity<InputState>,
    pub db_query_input: Entity<TextareaState>,
    pub db_running: bool,
    pub db_result: Option<QueryResult>,
    pub db_error: Option<String>,
    pub db_history: Vec<QueryHistoryItem>,
    pub db_selected_row: Option<usize>,

    // SSH, Terminal, SFTP, Tunnels
    pub ssh_sub_tab: SshSubTab,
    pub ssh_selected_alias: Option<String>,
    pub term_connected_alias: Option<String>,
    pub term_connecting: bool,
    pub term_session: Option<InteractiveSshSession>,
    pub term_screen: TerminalScreen,
    pub term_cmd_input: Entity<InputState>,

    pub sftp_path_input: Entity<InputState>,
    pub sftp_entries: Vec<SftpEntry>,
    pub sftp_loading: bool,
    pub sftp_selected_file: Option<String>,
    pub sftp_editor_input: Entity<TextareaState>,
    pub sftp_error: Option<String>,

    pub active_tunnels: Vec<TunnelInfo>,
    pub tunnel_remote_host: Entity<InputState>,
    pub tunnel_remote_port: Entity<InputState>,
    pub tunnel_local_port: Entity<InputState>,

    // MCP & Audit
    pub pending_approvals: Vec<ApprovalRequest>,
    pub audits: Vec<AuditRecord>,
    pub audit_alias_filter: Entity<InputState>,
    pub mcp_snippet_target: McpSnippetTarget,

    // Settings inputs
    pub set_max_rows: Entity<InputState>,
    pub set_max_bytes: Entity<InputState>,
    pub set_timeout_secs: Entity<InputState>,
    pub set_ext_terminal: Entity<InputState>,
}

impl KeystoneApp {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        vault: VaultStore,
        rt: Arc<tokio::runtime::Runtime>,
        tunnels: TunnelManager,
        broker: ApprovalBroker,
        ipc_port: Option<u16>,
        ipc_rx: Option<tokio::sync::mpsc::UnboundedReceiver<IpcUiSignal>>,
        initial_tab: NavTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = vault.get_settings().unwrap_or_default();
        let is_dark = resolve_dark_mode(settings.theme_mode);
        let connections = vault.list_connections().unwrap_or_default();
        let audits = vault.list_audits(100, None).unwrap_or_default();
        let db_history = vault.list_query_history(None, 30).unwrap_or_default();

        let selected_conn_id = connections.first().map(|c| c.id.clone());
        let db_selected_alias = connections
            .iter()
            .find(|c| c.kind.is_database())
            .map(|c| c.alias.clone());
        let ssh_selected_alias = connections
            .iter()
            .find(|c| c.kind == ConnectionKind::Ssh)
            .map(|c| c.alias.clone());

        let form = ConnectionForm {
            open: false,
            editing_id: None,
            kind: ConnectionKind::MySql,
            env: EnvTag::Dev,
            mcp_policy: McpPolicy::ReadOnly,
            use_tls: false,
            ssh_auth_kind: SshAuthKind::Password,
            ssh_exec_mode: SshExecMode::Auto,
            alias: cx.new(|cx| InputState::new(window, cx).placeholder("例如 prod-mysql / sg-jump02")),
            name: cx.new(|cx| InputState::new(window, cx).placeholder("展示名称（可留空同别名）")),
            host: cx.new(|cx| InputState::new(window, cx).placeholder("主机 IP / 域名（SQLite 留空）")),
            port: cx.new(|cx| InputState::new(window, cx).placeholder("3306")),
            username: cx.new(|cx| InputState::new(window, cx).placeholder("root")),
            database: cx.new(|cx| InputState::new(window, cx).placeholder("默认库名 / Redis DB / SQLite 文件路径")),
            password: cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("留空则保持原密码（DPAPI 加密存储）")),
            key_path: cx.new(|cx| InputState::new(window, cx).placeholder("例如 C:\\Users\\...\\.ssh\\id_ed25519")),
            passphrase: cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("私钥口令（可选）")),
            jump_host: cx.new(|cx| InputState::new(window, cx).placeholder("跳板机 SSH 别名（用于 DB 隧道或 ProxyJump）")),
            tags: cx.new(|cx| InputState::new(window, cx).placeholder("逗号分隔，例如 senmaas, mysql")),
            notes: cx.new(|cx| InputState::new(window, cx).placeholder("备注说明（严禁写明文密码）")),
        };

        let global_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder("搜索连接别名、主机、标签或审计 (Ctrl+K)...")
        });
        let db_table_filter = cx.new(|cx| InputState::new(window, cx).placeholder("筛选表名 / Key..."));
        let db_query_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(6)
                .default_value("SELECT 1;")
                .placeholder("输入 SQL 语句或 Redis 命令（例如 SELECT * FROM users LIMIT 20; 或 INFO server）")
        });

        let term_cmd_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("输入远端命令并点击「发送」或按 Enter...")
        });
        let sftp_path_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(".")
                .placeholder("远端目录路径，例如 /var/log 或 .")
        });
        let sftp_editor_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(14)
                .placeholder("点击左侧 SFTP 文件预览或编辑文本内容...")
        });

        let tunnel_remote_host = cx.new(|cx| InputState::new(window, cx).default_value("127.0.0.1").placeholder("远端目标主机"));
        let tunnel_remote_port = cx.new(|cx| InputState::new(window, cx).default_value("3306").placeholder("远端端口"));
        let tunnel_local_port = cx.new(|cx| InputState::new(window, cx).placeholder("本地端口（留空自动分配）"));

        let audit_alias_filter = cx.new(|cx| InputState::new(window, cx).placeholder("按连接别名过滤审计..."));

        let set_max_rows = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.mcp_max_rows.to_string())
        });
        let set_max_bytes = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.mcp_max_output_bytes.to_string())
        });
        let set_timeout_secs = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.query_timeout_secs.to_string())
        });
        let set_ext_terminal = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.external_terminal.clone())
        });

        // Bridge IPC signals (MCP approval requests & audit updates) to GPUI entity
        if let Some(mut rx) = ipc_rx {
            let (ui_tx, ui_rx) = async_channel::unbounded::<IpcUiSignal>();
            rt.spawn(async move {
                while let Some(sig) = rx.recv().await {
                    if ui_tx.send(sig).await.is_err() {
                        break;
                    }
                }
            });
            cx.spawn(async move |this, cx| {
                while let Ok(sig) = ui_rx.recv().await {
                    let _ = this.update(cx, |app, cx| match sig {
                        IpcUiSignal::ApprovalQueued(req) => {
                            if !app.pending_approvals.iter().any(|p| p.id == req.id) {
                                app.pending_approvals.push(req);
                            }
                            app.status_banner = Some((
                                "收到新的 AI (MCP) 审批请求，请前往「MCP 与审计」确认".into(),
                                false,
                            ));
                            cx.notify();
                        }
                        IpcUiSignal::AuditUpdated => {
                            app.reload_audits(cx);
                        }
                    });
                }
            })
            .detach();
        }

        // Periodic refresh of active tunnel metrics & pending approval queue
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_secs(2))
                .await;
            let res = this.update(cx, |app, cx| {
                let tunnels_mgr = app.tunnels.clone();
                let broker = app.broker.clone();
                let rt = app.rt.clone();
                let (t_list, p_list) = rt.block_on(async move {
                    (tunnels_mgr.list_tunnels().await, broker.list_pending().await)
                });
                let changed = t_list.len() != app.active_tunnels.len()
                    || p_list.len() != app.pending_approvals.len()
                    || t_list
                        .iter()
                        .zip(app.active_tunnels.iter())
                        .any(|(a, b)| a.bytes_in != b.bytes_in || a.bytes_out != b.bytes_out);
                app.active_tunnels = t_list;
                app.pending_approvals = p_list;
                if changed {
                    cx.notify();
                }
            });
            if res.is_err() {
                break;
            }
        })
        .detach();

        let mut term_screen = TerminalScreen::default();
        term_screen.push_system_line("Keystone SSH 交互终端就绪。请在左侧选择一个 SSH 连接并点击「连接终端」。");

        Self {
            vault,
            rt,
            tunnels,
            broker,
            ipc_port,
            active_tab: initial_tab,
            nav_expanded: true,
            show_inspector: true,
            is_dark,
            reduce_motion: false,
            icon_motions: IconMotions::default(),
            page_seq: 1,
            inspector_seq: 1,
            form_seq: 1,
            import_seq: 1,
            banner_seq: 1,
            ssh_sub_seq: 1,
            db_result_seq: 1,
            settings,
            status_banner: None,
            global_search,
            connections,
            selected_conn_id,
            kind_filter: None,
            testing_conn_id: None,
            form,
            import_modal_open: false,
            import_candidates: Vec::new(),
            import_selected: HashSet::new(),
            db_selected_alias,
            db_databases: Vec::new(),
            db_selected_database: None,
            db_tables: Vec::new(),
            db_selected_table: None,
            db_table_desc: None,
            db_table_filter,
            db_query_input,
            db_running: false,
            db_result: None,
            db_error: None,
            db_history,
            db_selected_row: None,
            ssh_sub_tab: SshSubTab::Terminal,
            ssh_selected_alias,
            term_connected_alias: None,
            term_connecting: false,
            term_session: None,
            term_screen,
            term_cmd_input,
            sftp_path_input,
            sftp_entries: Vec::new(),
            sftp_loading: false,
            sftp_selected_file: None,
            sftp_editor_input,
            sftp_error: None,
            active_tunnels: Vec::new(),
            tunnel_remote_host,
            tunnel_remote_port,
            tunnel_local_port,
            pending_approvals: Vec::new(),
            audits,
            audit_alias_filter,
            mcp_snippet_target: McpSnippetTarget::Antigravity,
            set_max_rows,
            set_max_bytes,
            set_timeout_secs,
            set_ext_terminal,
        }
    }

    pub fn palette(&self) -> ArgusPalette {
        ArgusPalette::of(self.is_dark)
    }

    pub fn is_reduced_motion(&self, cx: &App) -> bool {
        self.reduce_motion || cx.reduce_motion()
    }

    pub fn switch_tab(&mut self, tab: NavTab, cx: &mut Context<Self>) {
        if self.active_tab != tab {
            self.active_tab = tab;
            self.page_seq = self.page_seq.wrapping_add(1);
            if tab == NavTab::McpAudit {
                self.reload_audits(cx);
            }
            cx.notify();
        }
    }

    pub fn select_connection(&mut self, id: String, cx: &mut Context<Self>) {
        if self.selected_conn_id.as_deref() != Some(id.as_str()) {
            self.selected_conn_id = Some(id);
            self.inspector_seq = self.inspector_seq.wrapping_add(1);
            cx.notify();
        }
    }

    pub fn set_banner(&mut self, msg: impl Into<String>, is_error: bool, cx: &mut Context<Self>) {
        self.status_banner = Some((msg.into(), is_error));
        self.banner_seq = self.banner_seq.wrapping_add(1);
        cx.notify();
    }

    pub fn apply_theme_pref(&mut self, pref: ThemePreference, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.theme_mode = pref;
        let _ = self.vault.save_settings(&self.settings);
        self.is_dark = resolve_dark_mode(pref);
        Theme::change(
            if self.is_dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            Some(window),
            cx,
        );
        cx.notify();
    }

    pub fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = if self.is_dark {
            ThemePreference::Light
        } else {
            ThemePreference::Dark
        };
        self.apply_theme_pref(next, window, cx);
    }

    pub fn reload_connections(&mut self, cx: &mut Context<Self>) {
        if let Ok(list) = self.vault.list_connections() {
            self.connections = list;
            if self.selected_conn_id.as_ref().is_some_and(|id| !self.connections.iter().any(|c| &c.id == id)) {
                self.selected_conn_id = self.connections.first().map(|c| c.id.clone());
            }
            if self.db_selected_alias.is_none() {
                self.db_selected_alias = self
                    .connections
                    .iter()
                    .find(|c| c.kind.is_database())
                    .map(|c| c.alias.clone());
            }
            if self.ssh_selected_alias.is_none() {
                self.ssh_selected_alias = self
                    .connections
                    .iter()
                    .find(|c| c.kind == ConnectionKind::Ssh)
                    .map(|c| c.alias.clone());
            }
        }
        cx.notify();
    }

    pub fn reload_audits(&mut self, cx: &mut Context<Self>) {
        let filter = self.audit_alias_filter.read(cx).value().to_string();
        let f_opt = if filter.trim().is_empty() {
            None
        } else {
            Some(filter.as_str())
        };
        if let Ok(items) = self.vault.list_audits(120, f_opt) {
            self.audits = items;
        }
        cx.notify();
    }

    pub fn selected_connection(&self) -> Option<&ConnectionProfile> {
        let id = self.selected_conn_id.as_deref()?;
        self.connections.iter().find(|c| c.id == id)
    }

    pub fn open_new_connection_form(&mut self, kind: ConnectionKind, window: &mut Window, cx: &mut Context<Self>) {
        self.form.open = true;
        self.form_seq = self.form_seq.wrapping_add(1);
        self.form.editing_id = None;
        self.form.kind = kind;
        self.form.env = EnvTag::Dev;
        self.form.mcp_policy = McpPolicy::ReadOnly;
        self.form.use_tls = false;
        self.form.ssh_auth_kind = SshAuthKind::Password;
        self.form.ssh_exec_mode = SshExecMode::Auto;

        let default_port = if kind.default_port() > 0 {
            kind.default_port().to_string()
        } else {
            String::new()
        };
        self.form.alias.update(cx, |s, cx| s.set_value("", window, cx));
        self.form.name.update(cx, |s, cx| s.set_value("", window, cx));
        self.form.host.update(cx, |s, cx| s.set_value(if kind == ConnectionKind::Sqlite { "" } else { "127.0.0.1" }, window, cx));
        self.form.port.update(cx, |s, cx| s.set_value(default_port, window, cx));
        self.form.username.update(cx, |s, cx| s.set_value(if kind == ConnectionKind::Ssh || kind == ConnectionKind::MySql { "root" } else { "" }, window, cx));
        self.form.database.update(cx, |s, cx| s.set_value("", window, cx));
        self.form.password.update(cx, |s, cx| s.set_value("", window, cx));
        self.form.key_path.update(cx, |s, cx| s.set_value("", window, cx));
        self.form.passphrase.update(cx, |s, cx| s.set_value("", window, cx));
        self.form.jump_host.update(cx, |s, cx| s.set_value("", window, cx));
        self.form.tags.update(cx, |s, cx| s.set_value("", window, cx));
        self.form.notes.update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    pub fn open_edit_connection_form(&mut self, profile: &ConnectionProfile, window: &mut Window, cx: &mut Context<Self>) {
        self.form.open = true;
        self.form_seq = self.form_seq.wrapping_add(1);
        self.form.editing_id = Some(profile.id.clone());
        self.form.kind = profile.kind;
        self.form.env = profile.env;
        self.form.mcp_policy = profile.mcp_policy;
        self.form.use_tls = profile.use_tls;
        self.form.ssh_auth_kind = profile.ssh_auth_kind;
        self.form.ssh_exec_mode = profile.ssh_exec_mode;

        self.form.alias.update(cx, |s, cx| s.set_value(profile.alias.clone(), window, cx));
        self.form.name.update(cx, |s, cx| s.set_value(profile.name.clone(), window, cx));
        self.form.host.update(cx, |s, cx| s.set_value(profile.host.clone(), window, cx));
        self.form.port.update(cx, |s, cx| s.set_value(profile.port.to_string(), window, cx));
        self.form.username.update(cx, |s, cx| s.set_value(profile.username.clone(), window, cx));
        self.form.database.update(cx, |s, cx| s.set_value(profile.database.clone().unwrap_or_default(), window, cx));
        // Never prefill decrypted password into input box
        self.form.password.update(cx, |s, cx| s.set_value("", window, cx));
        self.form.key_path.update(cx, |s, cx| s.set_value(profile.ssh_key_path.clone().unwrap_or_default(), window, cx));
        self.form.passphrase.update(cx, |s, cx| s.set_value("", window, cx));
        self.form.jump_host.update(cx, |s, cx| s.set_value(profile.jump_host_alias.clone().unwrap_or_default(), window, cx));
        self.form.tags.update(cx, |s, cx| s.set_value(profile.tags.join(", "), window, cx));
        self.form.notes.update(cx, |s, cx| s.set_value(profile.notes.clone(), window, cx));
        cx.notify();
    }

    pub fn save_connection_form(&mut self, cx: &mut Context<Self>) {
        let alias = self.form.alias.read(cx).value().trim().to_string();
        if alias.is_empty() {
            self.set_banner("连接别名不能为空", true, cx);
            return;
        }
        let name = self.form.name.read(cx).value().trim().to_string();
        let host = self.form.host.read(cx).value().trim().to_string();
        let port = self
            .form
            .port
            .read(cx)
            .value()
            .trim()
            .parse::<u16>()
            .unwrap_or_else(|_| self.form.kind.default_port());
        let username = self.form.username.read(cx).value().trim().to_string();
        let db_val = self.form.database.read(cx).value().trim().to_string();
        let pw_val = self.form.password.read(cx).value().to_string();
        let key_val = self.form.key_path.read(cx).value().trim().to_string();
        let pp_val = self.form.passphrase.read(cx).value().to_string();
        let jump_val = self.form.jump_host.read(cx).value().trim().to_string();
        let tags_raw = self.form.tags.read(cx).value().to_string();
        let notes = self.form.notes.read(cx).value().to_string();

        let tags: Vec<String> = tags_raw
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        let profile = ConnectionProfile {
            id: self.form.editing_id.clone().unwrap_or_default(),
            alias: alias.clone(),
            name: if name.is_empty() { alias.clone() } else { name },
            kind: self.form.kind,
            env: self.form.env,
            mcp_policy: self.form.mcp_policy,
            host,
            port,
            username,
            database: if db_val.is_empty() { None } else { Some(db_val) },
            use_tls: self.form.use_tls,
            ssh_auth_kind: self.form.ssh_auth_kind,
            ssh_key_path: if key_val.is_empty() { None } else { Some(key_val) },
            ssh_exec_mode: self.form.ssh_exec_mode,
            jump_host_alias: if jump_val.is_empty() { None } else { Some(jump_val) },
            tags,
            notes,
            has_password: false,
            has_passphrase: false,
            has_inline_key: false,
            last_latency_ms: None,
            last_checked_at: None,
            created_at: String::new(),
            updated_at: String::new(),
        };

        let secret_input = if !pw_val.is_empty() || !pp_val.is_empty() {
            Some(ConnectionSecretInput {
                password: if pw_val.is_empty() { None } else { Some(pw_val) },
                passphrase: if pp_val.is_empty() { None } else { Some(pp_val) },
                inline_private_key: None,
            })
        } else {
            None
        };

        match self.vault.upsert_connection(profile, secret_input) {
            Ok(saved) => {
                self.form.open = false;
                self.selected_conn_id = Some(saved.id.clone());
                self.reload_connections(cx);
                self.set_banner(format!("已安全保存凭据「{}」（Windows DPAPI 加密）", saved.alias), false, cx);
            }
            Err(e) => {
                self.set_banner(format!("保存连接失败：{e}"), true, cx);
            }
        }
    }

    pub fn delete_selected_connection(&mut self, cx: &mut Context<Self>) {
        let Some(conn) = self.selected_connection().cloned() else {
            return;
        };
        match self.vault.delete_connection(&conn.id) {
            Ok(_) => {
                self.selected_conn_id = None;
                self.reload_connections(cx);
                self.set_banner(format!("已删除连接「{}」及其加密凭据", conn.alias), false, cx);
            }
            Err(e) => self.set_banner(format!("删除失败：{e}"), true, cx),
        }
    }

    pub fn update_selected_policy(&mut self, policy: McpPolicy, cx: &mut Context<Self>) {
        let Some(conn) = self.selected_connection().cloned() else {
            return;
        };
        if let Err(e) = self.vault.update_mcp_policy(&conn.id, policy) {
            self.set_banner(format!("更新策略失败：{e}"), true, cx);
            return;
        }
        self.reload_connections(cx);
        self.set_banner(
            format!("已将「{}」的 MCP 策略切换为「{}」", conn.alias, policy.label_zh()),
            false,
            cx,
        );
    }

    pub fn test_connection_async(&mut self, profile: ConnectionProfile, cx: &mut Context<Self>) {
        self.testing_conn_id = Some(profile.id.clone());
        cx.notify();

        let vault = self.vault.clone();
        let tunnels = self.tunnels.clone();
        let rt = self.rt.clone();
        let timeout = Duration::from_secs(self.settings.query_timeout_secs.min(15));
        let (tx, rx) = async_channel::bounded(1);

        let p_clone = profile.clone();
        rt.spawn(async move {
            let res = match p_clone.kind {
                ConnectionKind::Ssh => test_ssh_connection(&vault, &p_clone, timeout).await,
                _ => test_db_connection(&vault, &tunnels, &p_clone, timeout).await,
            };
            let _ = tx.send(res).await;
        });

        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.recv().await {
                let _ = this.update(cx, |app, cx| {
                    app.testing_conn_id = None;
                    match res {
                        Ok(ms) => {
                            let _ = app.vault.update_latency(&profile.id, Some(ms));
                            app.reload_connections(cx);
                            app.set_banner(
                                format!("连接「{}」测活成功，延迟 {} ms", profile.alias, ms),
                                false,
                                cx,
                            );
                        }
                        Err(e) => {
                            let _ = app.vault.update_latency(&profile.id, None);
                            app.reload_connections(cx);
                            app.set_banner(format!("连接「{}」失败：{e}", profile.alias), true, cx);
                        }
                    }
                });
            }
        })
        .detach();
    }

    pub fn open_import_modal(&mut self, cx: &mut Context<Self>) {
        let found = scan_local_configs();
        let existing: HashSet<String> = self
            .connections
            .iter()
            .map(|c| c.alias.to_ascii_lowercase())
            .collect();
        self.import_selected.clear();
        for (i, c) in found.iter().enumerate() {
            if !existing.contains(&c.alias.to_ascii_lowercase()) {
                self.import_selected.insert(i);
            }
        }
        self.import_candidates = found;
        self.import_modal_open = true;
        self.import_seq = self.import_seq.wrapping_add(1);
        cx.notify();
    }

    pub fn execute_import_selected(&mut self, cx: &mut Context<Self>) {
        let mut imported = 0usize;
        let mut skipped = 0usize;
        let existing: HashSet<String> = self
            .connections
            .iter()
            .map(|c| c.alias.to_ascii_lowercase())
            .collect();

        for (idx, cand) in self.import_candidates.iter().enumerate() {
            if !self.import_selected.contains(&idx) {
                continue;
            }
            if existing.contains(&cand.alias.to_ascii_lowercase()) {
                skipped += 1;
                continue;
            }
            if self
                .vault
                .upsert_connection(cand.clone().into_profile(), None)
                .is_ok()
            {
                imported += 1;
            }
        }
        self.import_modal_open = false;
        self.reload_connections(cx);
        self.set_banner(
            format!("本机配置导入完成：新增 {imported} 条，跳过重复 {skipped} 条（默认策略均为「仅只读」）"),
            false,
            cx,
        );
    }

    // ── Database Studio Actions ──────────────────────────────────────────────

    pub fn db_load_schema(&mut self, alias: String, cx: &mut Context<Self>) {
        let Some(profile) = self.connections.iter().find(|c| c.alias == alias).cloned() else {
            return;
        };
        self.db_selected_alias = Some(alias.clone());
        self.db_selected_database = profile.database.clone();
        self.db_tables.clear();
        self.db_table_desc = None;
        self.db_error = None;
        cx.notify();

        let vault = self.vault.clone();
        let tunnels = self.tunnels.clone();
        let rt = self.rt.clone();
        let timeout = Duration::from_secs(self.settings.query_timeout_secs);
        let (tx, rx) = async_channel::bounded(1);

        rt.spawn(async move {
            let dbs = list_databases(&vault, &tunnels, &profile, timeout)
                .await
                .unwrap_or_default();
            let active_db = profile
                .database
                .clone()
                .or_else(|| dbs.first().cloned());
            let tables = list_tables(
                &vault,
                &tunnels,
                &profile,
                active_db.as_deref(),
                None,
                timeout,
            )
            .await;
            let _ = tx.send((dbs, active_db, tables)).await;
        });

        cx.spawn(async move |this, cx| {
            if let Ok((dbs, active_db, tables_res)) = rx.recv().await {
                let _ = this.update(cx, |app, cx| {
                    app.db_databases = dbs;
                    if app.db_selected_database.is_none() {
                        app.db_selected_database = active_db;
                    }
                    match tables_res {
                        Ok(t) => app.db_tables = t,
                        Err(e) => app.db_error = Some(format!("加载表结构失败：{e}")),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn db_select_database(&mut self, db_name: String, cx: &mut Context<Self>) {
        self.db_selected_database = Some(db_name.clone());
        let Some(alias) = self.db_selected_alias.clone() else { return };
        let Some(profile) = self.connections.iter().find(|c| c.alias == alias).cloned() else {
            return;
        };
        let vault = self.vault.clone();
        let tunnels = self.tunnels.clone();
        let rt = self.rt.clone();
        let timeout = Duration::from_secs(self.settings.query_timeout_secs);
        let (tx, rx) = async_channel::bounded(1);

        rt.spawn(async move {
            let tables = list_tables(&vault, &tunnels, &profile, Some(&db_name), None, timeout).await;
            let _ = tx.send(tables).await;
        });

        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.recv().await {
                let _ = this.update(cx, |app, cx| {
                    match res {
                        Ok(t) => {
                            app.db_tables = t;
                            app.db_error = None;
                        }
                        Err(e) => app.db_error = Some(format!("切换库失败：{e}")),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn db_inspect_table(&mut self, table_name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.db_selected_table = Some(table_name.clone());
        let Some(alias) = self.db_selected_alias.clone() else { return };
        let Some(profile) = self.connections.iter().find(|c| c.alias == alias).cloned() else {
            return;
        };

        // Pre-populate quick preview query
        let quick_q = match profile.kind {
            ConnectionKind::Redis => format!("GET {table_name}"),
            ConnectionKind::MySql => format!("SELECT * FROM `{table_name}` LIMIT 50;"),
            _ => format!("SELECT * FROM {table_name} LIMIT 50;"),
        };
        self.db_query_input
            .update(cx, |s, cx| s.set_value(quick_q, window, cx));

        let vault = self.vault.clone();
        let tunnels = self.tunnels.clone();
        let rt = self.rt.clone();
        let db = self.db_selected_database.clone();
        let timeout = Duration::from_secs(self.settings.query_timeout_secs);
        let (tx, rx) = async_channel::bounded(1);

        rt.spawn(async move {
            let desc = describe_table(&vault, &tunnels, &profile, db.as_deref(), &table_name, timeout).await;
            let _ = tx.send(desc).await;
        });

        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.recv().await {
                let _ = this.update(cx, |app, cx| {
                    if let Ok(d) = res {
                        app.db_table_desc = Some(d);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn db_run_query(&mut self, cx: &mut Context<Self>) {
        let Some(alias) = self.db_selected_alias.clone() else {
            self.set_banner("请先选择一个数据库连接", true, cx);
            return;
        };
        let Some(profile) = self.connections.iter().find(|c| c.alias == alias).cloned() else {
            return;
        };
        let sql = self.db_query_input.read(cx).value().trim().to_string();
        if sql.is_empty() {
            return;
        }

        self.db_running = true;
        self.db_error = None;
        self.db_selected_row = None;
        cx.notify();

        let vault = self.vault.clone();
        let tunnels = self.tunnels.clone();
        let rt = self.rt.clone();
        let db = self.db_selected_database.clone();
        let timeout = Duration::from_secs(self.settings.query_timeout_secs);
        let (tx, rx) = async_channel::bounded(1);

        let sql_c = sql.clone();
        rt.spawn(async move {
            let res = execute_query(
                &vault,
                &tunnels,
                &profile,
                db.as_deref(),
                &sql_c,
                QueryOptions {
                    max_rows: 500,
                    max_cell_chars: 4096,
                    timeout,
                },
            )
            .await;
            let _ = tx.send(res).await;
        });

        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.recv().await {
                let _ = this.update(cx, |app, cx| {
                    app.db_running = false;
                    match res {
                        Ok(qr) => {
                            let row_n = qr.rows.len() as u64;
                            let _ = app.vault.record_query_history(
                                &alias,
                                &sql,
                                qr.elapsed_ms,
                                Some(row_n),
                                true,
                            );
                            let _ = app.vault.record_audit(&NewAuditRecord {
                                source: "gui".into(),
                                tool: "db_query".into(),
                                alias: alias.clone(),
                                action_summary: sql.chars().take(300).collect(),
                                risk_level: "gui".into(),
                                decision: "Allowed".into(),
                                elapsed_ms: qr.elapsed_ms,
                                rows_or_bytes: Some(row_n),
                                error_message: None,
                            });
                            app.db_result = Some(qr);
                            app.db_result_seq = app.db_result_seq.wrapping_add(1);
                            app.db_history = app.vault.list_query_history(None, 30).unwrap_or_default();
                            app.reload_audits(cx);
                        }
                        Err(e) => {
                            let _ = app.vault.record_query_history(&alias, &sql, 0, None, false);
                            app.db_error = Some(e.to_string());
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    // ── SSH / Terminal / SFTP / Tunnel Actions ───────────────────────────────

    pub fn ssh_connect_terminal(&mut self, cx: &mut Context<Self>) {
        let Some(alias) = self.ssh_selected_alias.clone() else {
            self.set_banner("请先选择一个 SSH 连接", true, cx);
            return;
        };
        let Some(profile) = self.connections.iter().find(|c| c.alias == alias).cloned() else {
            return;
        };

        if let Some(prev) = self.term_session.take() {
            prev.close();
        }
        self.term_connecting = true;
        self.term_screen
            .push_system_line(&format!("正在连接 {} ({}@{}:{}) ...", profile.alias, profile.username, profile.host, profile.port));
        cx.notify();

        let vault = self.vault.clone();
        let rt = self.rt.clone();
        let timeout = Duration::from_secs(self.settings.query_timeout_secs);
        let (ready_tx, ready_rx) = async_channel::bounded(1);
        let (evt_tx, evt_rx) = async_channel::unbounded::<PtyEvent>();

        rt.spawn(async move {
            match InteractiveSshSession::spawn(&vault, &profile, 132, 36, timeout).await {
                Ok((sess, mut pty_rx)) => {
                    let _ = ready_tx.send(Ok(sess)).await;
                    while let Some(ev) = pty_rx.recv().await {
                        if evt_tx.send(ev).await.is_err() {
                            break;
                        }
                    }
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e.to_string())).await;
                }
            }
        });

        let alias_c = alias.clone();
        cx.spawn(async move |this, cx| {
            if let Ok(res) = ready_rx.recv().await {
                let ok = this
                    .update(cx, |app, cx| {
                        app.term_connecting = false;
                        match res {
                            Ok(sess) => {
                                app.term_session = Some(sess);
                                app.term_connected_alias = Some(alias_c.clone());
                                app.term_screen.push_system_line(&format!("已连接到 {alias_c} (PTY xterm-256color)"));
                                cx.notify();
                                true
                            }
                            Err(e) => {
                                app.term_connected_alias = None;
                                app.term_screen.push_system_line(&format!("连接失败：{e}"));
                                cx.notify();
                                false
                            }
                        }
                    })
                    .unwrap_or(false);

                if ok {
                    while let Ok(ev) = evt_rx.recv().await {
                        let keep = this
                            .update(cx, |app, cx| match ev {
                                PtyEvent::Data(bytes) => {
                                    app.term_screen.feed(&bytes);
                                    cx.notify();
                                    true
                                }
                                PtyEvent::Closed(reason) => {
                                    app.term_session = None;
                                    app.term_connected_alias = None;
                                    app.term_screen
                                        .push_system_line(&format!("[会话已断开: {reason}]"));
                                    cx.notify();
                                    false
                                }
                            })
                            .unwrap_or(false);
                        if !keep {
                            break;
                        }
                    }
                }
            }
        })
        .detach();
    }

    pub fn ssh_send_terminal_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cmd = self.term_cmd_input.read(cx).value().to_string();
        if let Some(sess) = &self.term_session {
            sess.send_text(&format!("{cmd}\n"));
            self.term_cmd_input.update(cx, |s, cx| s.set_value("", window, cx));
        } else {
            self.set_banner("终端尚未连接，请先点击「连接终端」", true, cx);
        }
    }

    pub fn launch_external_terminal(&mut self, profile: &ConnectionProfile, cx: &mut Context<Self>) {
        let user = if profile.username.is_empty() {
            "root"
        } else {
            profile.username.as_str()
        };
        let port = if profile.port == 0 { 22 } else { profile.port };
        let mut ssh_args = vec![
            "ssh".to_string(),
            format!("{user}@{}", profile.host),
            "-p".to_string(),
            port.to_string(),
        ];
        if let Some(kp) = profile.ssh_key_path.as_deref().filter(|s| !s.is_empty()) {
            ssh_args.push("-i".into());
            ssh_args.push(kp.into());
        }

        let term_bin = if self.settings.external_terminal.trim().is_empty() {
            "wt.exe"
        } else {
            self.settings.external_terminal.trim()
        };

        let spawn_res = if term_bin.to_ascii_lowercase().contains("wt") {
            std::process::Command::new(term_bin)
                .arg("new-tab")
                .arg("--title")
                .arg(&profile.alias)
                .args(&ssh_args)
                .spawn()
        } else {
            std::process::Command::new("cmd")
                .args(["/C", "start", ""])
                .args(&ssh_args)
                .spawn()
        };

        match spawn_res {
            Ok(_) => self.set_banner(format!("已在外部终端打开 {}", profile.alias), false, cx),
            Err(e) => self.set_banner(format!("拉起外部终端失败：{e}"), true, cx),
        }
    }

    pub fn sftp_refresh(&mut self, cx: &mut Context<Self>) {
        let Some(alias) = self.ssh_selected_alias.clone() else {
            self.set_banner("请先选择一个 SSH 连接", true, cx);
            return;
        };
        let Some(profile) = self.connections.iter().find(|c| c.alias == alias).cloned() else {
            return;
        };
        let dir = self.sftp_path_input.read(cx).value().trim().to_string();
        self.sftp_loading = true;
        self.sftp_error = None;
        cx.notify();

        let vault = self.vault.clone();
        let rt = self.rt.clone();
        let timeout = Duration::from_secs(self.settings.query_timeout_secs);
        let (tx, rx) = async_channel::bounded(1);

        rt.spawn(async move {
            let res = sftp_list_dir(&vault, &profile, &dir, timeout).await;
            let _ = tx.send(res).await;
        });

        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.recv().await {
                let _ = this.update(cx, |app, cx| {
                    app.sftp_loading = false;
                    match res {
                        Ok(entries) => app.sftp_entries = entries,
                        Err(e) => app.sftp_error = Some(e.to_string()),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn sftp_open_file(&mut self, remote_path: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(alias) = self.ssh_selected_alias.clone() else { return };
        let Some(profile) = self.connections.iter().find(|c| c.alias == alias).cloned() else {
            return;
        };
        self.sftp_selected_file = Some(remote_path.clone());
        self.sftp_loading = true;
        cx.notify();

        let vault = self.vault.clone();
        let rt = self.rt.clone();
        let timeout = Duration::from_secs(self.settings.query_timeout_secs);
        let (tx, rx) = async_channel::bounded(1);

        rt.spawn(async move {
            let res = sftp_read_text(&vault, &profile, &remote_path, 128 * 1024, timeout).await;
            let _ = tx.send(res).await;
        });

        let editor = self.sftp_editor_input.clone();
        let win_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.recv().await {
                let _ = this.update(cx, |app, cx| {
                    app.sftp_loading = false;
                    match res {
                        Ok((text, truncated)) => {
                            let _ = win_handle.update(cx, |_, window, cx| {
                                editor.update(cx, |s, cx| s.set_value(text, window, cx));
                            });
                            if truncated {
                                app.set_banner("文件较大，仅加载前 128 KB 预览", false, cx);
                            }
                        }
                        Err(e) => app.sftp_error = Some(format!("读取失败：{e}")),
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn sftp_save_current_file(&mut self, cx: &mut Context<Self>) {
        let Some(alias) = self.ssh_selected_alias.clone() else { return };
        let Some(profile) = self.connections.iter().find(|c| c.alias == alias).cloned() else {
            return;
        };
        let Some(remote_path) = self.sftp_selected_file.clone() else {
            return;
        };
        let content = self.sftp_editor_input.read(cx).value().to_string();

        let vault = self.vault.clone();
        let rt = self.rt.clone();
        let timeout = Duration::from_secs(self.settings.query_timeout_secs);
        let (tx, rx) = async_channel::bounded(1);

        rt.spawn(async move {
            let res = sftp_write_bytes(&vault, &profile, &remote_path, content.as_bytes(), timeout).await;
            let _ = tx.send((remote_path, res)).await;
        });

        cx.spawn(async move |this, cx| {
            if let Ok((path, res)) = rx.recv().await {
                let _ = this.update(cx, |app, cx| match res {
                    Ok(n) => app.set_banner(format!("SFTP 已写入 {path} ({n} 字节)"), false, cx),
                    Err(e) => app.set_banner(format!("SFTP 写入失败：{e}"), true, cx),
                });
            }
        })
        .detach();
    }

    pub fn start_manual_tunnel(&mut self, cx: &mut Context<Self>) {
        let Some(ssh_alias) = self.ssh_selected_alias.clone() else {
            self.set_banner("请先选择一个 SSH 跳板机连接", true, cx);
            return;
        };
        let r_host = self.tunnel_remote_host.read(cx).value().trim().to_string();
        let Ok(r_port) = self.tunnel_remote_port.read(cx).value().trim().parse::<u16>() else {
            self.set_banner("请输入有效的远端端口", true, cx);
            return;
        };
        let l_port = self
            .tunnel_local_port
            .read(cx)
            .value()
            .trim()
            .parse::<u16>()
            .ok();

        let vault = self.vault.clone();
        let tunnels = self.tunnels.clone();
        let rt = self.rt.clone();
        let timeout = Duration::from_secs(self.settings.query_timeout_secs);
        let (tx, rx) = async_channel::bounded(1);

        rt.spawn(async move {
            let res = tunnels
                .ensure_tunnel(&vault, &ssh_alias, &r_host, r_port, l_port, None, timeout)
                .await;
            let list = tunnels.list_tunnels().await;
            let _ = tx.send((res, list)).await;
        });

        cx.spawn(async move |this, cx| {
            if let Ok((res, list)) = rx.recv().await {
                let _ = this.update(cx, |app, cx| {
                    app.active_tunnels = list;
                    match res {
                        Ok(info) => app.set_banner(
                            format!("隧道已建立：{} → {}:{}", info.local_addr, info.remote_host, info.remote_port),
                            false,
                            cx,
                        ),
                        Err(e) => app.set_banner(format!("建立隧道失败：{e}"), true, cx),
                    }
                });
            }
        })
        .detach();
    }

    pub fn stop_tunnel(&mut self, tunnel_id: String, cx: &mut Context<Self>) {
        let tunnels = self.tunnels.clone();
        let rt = self.rt.clone();
        let list = rt.block_on(async move {
            tunnels.stop_tunnel(&tunnel_id).await;
            tokio::time::sleep(Duration::from_millis(80)).await;
            tunnels.list_tunnels().await
        });
        self.active_tunnels = list;
        self.set_banner("已关闭端口转发隧道", false, cx);
    }

    // ── MCP Approval & Settings ──────────────────────────────────────────────

    pub fn resolve_approval(&mut self, req_id: String, outcome: ApprovalOutcome, cx: &mut Context<Self>) {
        let broker = self.broker.clone();
        let rt = self.rt.clone();
        let pending = rt.block_on(async move {
            broker.resolve(&req_id, outcome).await;
            broker.list_pending().await
        });
        self.pending_approvals = pending;
        self.reload_audits(cx);
        cx.notify();
    }

    pub fn save_settings_from_inputs(&mut self, cx: &mut Context<Self>) {
        if let Ok(v) = self.set_max_rows.read(cx).value().trim().parse::<usize>() {
            self.settings.mcp_max_rows = v.clamp(10, 1000);
        }
        if let Ok(v) = self.set_max_bytes.read(cx).value().trim().parse::<usize>() {
            self.settings.mcp_max_output_bytes = v.clamp(1024, 512 * 1024);
        }
        if let Ok(v) = self.set_timeout_secs.read(cx).value().trim().parse::<u64>() {
            self.settings.query_timeout_secs = v.clamp(3, 300);
        }
        let ext = self.set_ext_terminal.read(cx).value().trim().to_string();
        if !ext.is_empty() {
            self.settings.external_terminal = ext;
        }
        match self.vault.save_settings(&self.settings) {
            Ok(_) => self.set_banner("设置已保存", false, cx),
            Err(e) => self.set_banner(format!("保存设置失败：{e}"), true, cx),
        }
    }

    pub fn mcp_config_snippet(&self, target: McpSnippetTarget) -> String {
        let exe = std::env::current_exe()
            .ok()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| "keystone.exe".to_string());
        let escaped_json = exe.replace('\\', "\\\\");
        match target {
            McpSnippetTarget::Antigravity | McpSnippetTarget::ClaudeCode => format!(
                "{{\n  \"mcpServers\": {{\n    \"keystone\": {{\n      \"command\": \"{escaped_json}\",\n      \"args\": [\"--mcp\"]\n    }}\n  }}\n}}"
            ),
            McpSnippetTarget::DeepSeekHarness => format!(
                "- insert:\n    - id: mcp-keystone\n      name: '@deepseek-ai/dsh-mcp-client'\n      config:\n        serverName: keystone\n        transport: stdio\n        command: '{exe}'\n        args:\n          - '--mcp'"
            ),
            McpSnippetTarget::Codex => format!(
                "[mcp_servers.keystone]\ncommand = \"{escaped_json}\"\nargs = [\"--mcp\"]"
            ),
        }
    }
}
