use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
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
    ImportCandidate, McpPolicy, NewAuditRecord, SshAuthKind, SshExecMode, ThemePreference,
    VaultStore, scan_local_configs,
};

use crate::motion::IconMotions;
use crate::terminal::{TerminalEmulator, TerminalSelection};
use crate::theme::{ArgusPalette, resolve_dark_mode, sync_gpui_theme};
use crate::updater::{
    CURRENT_VERSION, DownloadProgress, InstallMode, UpdatePhase, check_for_updates,
    download_update, launch_update_and_prepare_exit,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GlobalTab {
    Workspace,
    Terminal(u64),
    Database(u64),
    Sftp(u64),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NavTab {
    Overview,
    Vaults,
    Tunnels,
    McpAudit,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VaultViewMode {
    Table,
    Cards,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum McpSnippetTarget {
    Antigravity,
    DeepSeekHarness,
    ClaudeCode,
    Codex,
}

pub struct SshTerminalTab {
    pub id: u64,
    pub alias: String,
    pub connecting: bool,
    pub session: Option<InteractiveSshSession>,
    pub emulator: TerminalEmulator,
    pub selection: Option<TerminalSelection>,
    pub last_activity: Instant,
    pub focus_handle: FocusHandle,
    pub last_size_px: Rc<Cell<(u16, u16)>>,
    pub canvas_origin: Rc<Cell<(f32, f32)>>,
}

pub struct DbWorkspaceTab {
    pub id: u64,
    pub alias: String,
    pub databases: Vec<String>,
    pub selected_database: Option<String>,
    pub tables: Vec<TableSummary>,
    pub selected_table: Option<String>,
    pub table_desc: Option<TableDescription>,
    pub table_filter: Entity<InputState>,
    pub query_input: Entity<TextareaState>,
    pub result_filter: Entity<InputState>,
    pub running: bool,
    pub result: Option<QueryResult>,
    pub error: Option<String>,
    pub selected_cell: Option<(usize, usize)>,
    pub result_seq: u64,
    pub _query_sub: Subscription,
}

pub struct SshSftpTab {
    pub id: u64,
    pub alias: String,
    pub path_input: Entity<InputState>,
    pub entries: Vec<SftpEntry>,
    pub loading: bool,
    pub selected_file: Option<String>,
    pub editor_input: Entity<TextareaState>,
    pub error: Option<String>,
}

pub struct SshPasswordPrompt {
    pub alias: String,
    pub username: String,
    pub endpoint: String,
    pub open_sftp: bool,
    pub remember_dpapi: bool,
    pub password_input: Entity<InputState>,
    pub _sub: Subscription,
}

#[derive(Clone)]
pub enum ContextMenuTarget {
    Connection(String),
    Terminal(u64),
    DbCell { tab_id: u64, row: usize, col: usize },
}

#[derive(Clone)]
pub struct ContextMenuState {
    pub pos: Point<Pixels>,
    pub seq: u64,
    pub target: ContextMenuTarget,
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
    pub root_focus: FocusHandle,

    // Shell / Theme / Motion / Global Tabs
    pub global_tab: GlobalTab,
    pub active_tab: NavTab,
    pub nav_expanded: bool,
    pub show_inspector: bool,
    pub is_dark: bool,
    pub cursor_blink_on: bool,
    pub term_drawer_open: bool,
    pub icon_motions: IconMotions,
    pub page_seq: u64,
    pub inspector_seq: u64,
    pub form_seq: u64,
    pub import_seq: u64,
    pub banner_seq: u64,
    pub settings: AppSettings,
    pub status_banner: Option<(String, bool)>,

    // Unified Vaults (SSH + DB)
    pub vault_search: Entity<InputState>,
    pub vault_view_mode: VaultViewMode,
    pub vault_tag_filter: Option<String>,
    pub vault_favorites_only: bool,
    pub connections: Vec<ConnectionProfile>,
    pub selected_conn_id: Option<String>,
    pub kind_filter: Option<ConnectionKind>,
    pub testing_conn_id: Option<String>,
    pub batch_pinging: bool,
    pub form: ConnectionForm,

    // Modals, Context Menu, Ctrl+K Command Palette
    pub import_modal_open: bool,
    pub import_candidates: Vec<ImportCandidate>,
    pub import_selected: HashSet<usize>,
    pub confirm_delete: Option<ConnectionProfile>,
    pub confirm_delete_seq: u64,
    pub ssh_pw_prompt: Option<SshPasswordPrompt>,
    pub ssh_pw_seq: u64,
    pub cmd_palette_open: bool,
    pub cmd_palette_seq: u64,
    pub cmd_palette_input: Entity<InputState>,
    pub cmd_palette_idx: usize,
    pub _cmd_palette_sub: Subscription,
    pub context_menu: Option<ContextMenuState>,
    pub context_menu_seq: u64,

    // Dynamic Session Tabs
    pub next_tab_id: u64,
    pub ssh_term_tabs: Vec<SshTerminalTab>,
    pub db_tabs: Vec<DbWorkspaceTab>,
    pub ssh_sftp_tabs: Vec<SshSftpTab>,

    // Tunnels
    pub ssh_tunnel_host_alias: Option<String>,
    pub active_tunnels: Vec<TunnelInfo>,
    pub tunnel_remote_host: Entity<InputState>,
    pub tunnel_remote_port: Entity<InputState>,
    pub tunnel_local_port: Entity<InputState>,

    // MCP & Audit
    pub pending_approvals: Vec<ApprovalRequest>,
    pub audits: Vec<AuditRecord>,
    pub audit_alias_filter: Entity<InputState>,
    pub mcp_snippet_target: McpSnippetTarget,

    // Settings inputs & Auto-Updater
    pub set_max_rows: Entity<InputState>,
    pub set_max_bytes: Entity<InputState>,
    pub set_timeout_secs: Entity<InputState>,
    pub set_ext_terminal: Entity<InputState>,
    pub set_update_proxy: Entity<InputState>,
    pub install_mode: InstallMode,
    pub update_phase: UpdatePhase,
    pub update_banner_dismissed: bool,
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
        just_updated: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = vault.get_settings().unwrap_or_default();
        let is_dark = resolve_dark_mode(settings.theme_mode);
        let connections = vault.list_connections().unwrap_or_default();
        let audits = vault.list_audits(120, None).unwrap_or_default();

        let selected_conn_id = connections.first().map(|c| c.id.clone());
        let ssh_tunnel_host_alias = connections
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

        let vault_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder("搜索别名、主机、用户名、标签... (Ctrl+K 极速直达)")
        });
        let cmd_palette_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("输入连接别名或命令，按 Enter 秒开终端 / 数据库...")
        });
        let _cmd_palette_sub =
            cx.subscribe_in(&cmd_palette_input, window, |this, _, ev, window, cx| match ev {
                InputEvent::Change => {
                    this.cmd_palette_idx = 0;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.execute_command_palette_selected(window, cx);
                }
                _ => {}
            });

        let tunnel_remote_host = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("127.0.0.1")
                .placeholder("远端目标主机")
        });
        let tunnel_remote_port = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("3306")
                .placeholder("远端端口")
        });
        let tunnel_local_port = cx.new(|cx| {
            InputState::new(window, cx).placeholder("本地端口（留空自动分配）")
        });
        let audit_alias_filter = cx.new(|cx| {
            InputState::new(window, cx).placeholder("按连接别名过滤审计...")
        });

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
        let set_update_proxy = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(settings.update_proxy_url.clone())
                .placeholder("留空直连 GitHub，或填写镜像前缀如 https://gh-proxy.com")
        });
        let install_mode = InstallMode::detect();

        // Silent background update check 8 seconds after startup
        if settings.auto_check_updates {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_secs(8))
                    .await;
                let _ = this.update(cx, |app, cx| {
                    app.check_updates_async(true, cx);
                });
            })
            .detach();
        }

        // IPC real-time MCP approval & audit signals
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
                            app.set_banner(
                                "收到新的 AI (MCP) 审批请求，请前往「MCP 与审计」确认",
                                false,
                                cx,
                            );
                        }
                        IpcUiSignal::AuditUpdated => app.reload_audits(cx),
                    });
                }
            })
            .detach();
        }

        // Crisp 540ms native terminal cursor blink timer (zero CPU cost when not on a terminal tab)
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(540))
                .await;
            let res = this.update(cx, |app, cx| {
                if let GlobalTab::Terminal(tid) = app.global_tab {
                    let recently_active = app
                        .ssh_term_tabs
                        .iter()
                        .find(|t| t.id == tid)
                        .is_some_and(|t| t.last_activity.elapsed() < Duration::from_millis(450));
                    if recently_active {
                        if !app.cursor_blink_on {
                            app.cursor_blink_on = true;
                            cx.notify();
                        }
                    } else {
                        app.cursor_blink_on = !app.cursor_blink_on;
                        cx.notify();
                    }
                }
            });
            if res.is_err() {
                break;
            }
        })
        .detach();

        // Periodic refresh of active tunnels & pending approvals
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

        Self {
            vault,
            rt,
            tunnels,
            broker,
            ipc_port,
            root_focus: cx.focus_handle(),
            global_tab: GlobalTab::Workspace,
            active_tab: initial_tab,
            nav_expanded: true,
            show_inspector: true,
            is_dark,
            cursor_blink_on: true,
            term_drawer_open: false,
            icon_motions: IconMotions::default(),
            page_seq: 1,
            inspector_seq: 1,
            form_seq: 1,
            import_seq: 1,
            banner_seq: 1,
            settings,
            status_banner: if just_updated {
                Some((
                    format!("Keystone 已成功更新至 v{CURRENT_VERSION}"),
                    false,
                ))
            } else {
                None
            },
            vault_search,
            vault_view_mode: VaultViewMode::Table,
            vault_tag_filter: None,
            vault_favorites_only: false,
            connections,
            selected_conn_id,
            kind_filter: None,
            testing_conn_id: None,
            batch_pinging: false,
            form,
            import_modal_open: false,
            import_candidates: Vec::new(),
            import_selected: HashSet::new(),
            confirm_delete: None,
            confirm_delete_seq: 1,
            ssh_pw_prompt: None,
            ssh_pw_seq: 1,
            cmd_palette_open: false,
            cmd_palette_seq: 1,
            cmd_palette_input,
            cmd_palette_idx: 0,
            _cmd_palette_sub,
            context_menu: None,
            context_menu_seq: 1,
            next_tab_id: 1,
            ssh_term_tabs: Vec::new(),
            db_tabs: Vec::new(),
            ssh_sftp_tabs: Vec::new(),
            ssh_tunnel_host_alias,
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
            set_update_proxy,
            install_mode,
            update_phase: UpdatePhase::Idle,
            update_banner_dismissed: false,
        }
    }

    pub fn palette(&self) -> ArgusPalette {
        ArgusPalette::of(self.is_dark)
    }

    pub fn is_reduced_motion(&self, cx: &App) -> bool {
        self.settings.reduce_motion || cx.reduce_motion()
    }

    pub fn set_banner(&mut self, msg: impl Into<String>, is_error: bool, cx: &mut Context<Self>) {
        self.status_banner = Some((msg.into(), is_error));
        self.banner_seq = self.banner_seq.wrapping_add(1);
        cx.notify();
    }

    pub fn open_context_menu(
        &mut self,
        pos: Point<Pixels>,
        target: ContextMenuTarget,
        cx: &mut Context<Self>,
    ) {
        self.context_menu_seq = self.context_menu_seq.wrapping_add(1);
        self.context_menu = Some(ContextMenuState {
            pos,
            seq: self.context_menu_seq,
            target,
        });
        cx.notify();
    }

    pub fn close_context_menu(&mut self, cx: &mut Context<Self>) {
        if self.context_menu.take().is_some() {
            cx.notify();
        }
    }

    // ── Global Tab & Shortcut Navigation ─────────────────────────────────────

    pub fn ordered_global_tabs(&self) -> Vec<GlobalTab> {
        let mut out = vec![GlobalTab::Workspace];
        for t in &self.ssh_term_tabs {
            out.push(GlobalTab::Terminal(t.id));
        }
        for d in &self.db_tabs {
            out.push(GlobalTab::Database(d.id));
        }
        for s in &self.ssh_sftp_tabs {
            out.push(GlobalTab::Sftp(s.id));
        }
        out
    }

    pub fn switch_global_tab(
        &mut self,
        tab: GlobalTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        if self.global_tab != tab {
            self.global_tab = tab;
            self.page_seq = self.page_seq.wrapping_add(1);
        }
        if let GlobalTab::Terminal(tid) = tab {
            if let Some(t) = self.ssh_term_tabs.iter().find(|t| t.id == tid) {
                t.focus_handle.focus(window, cx);
            }
        }
        cx.notify();
    }

    pub fn cycle_global_tab(&mut self, backward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let tabs = self.ordered_global_tabs();
        if tabs.len() <= 1 {
            return;
        }
        let cur = tabs
            .iter()
            .position(|&t| t == self.global_tab)
            .unwrap_or(0);
        let next = if backward {
            (cur + tabs.len() - 1) % tabs.len()
        } else {
            (cur + 1) % tabs.len()
        };
        self.switch_global_tab(tabs[next], window, cx);
    }

    pub fn close_active_global_tab(&mut self, cx: &mut Context<Self>) {
        match self.global_tab {
            GlobalTab::Workspace => {}
            GlobalTab::Terminal(id) => self.ssh_close_terminal_tab(id, cx),
            GlobalTab::Database(id) => self.db_close_tab(id, cx),
            GlobalTab::Sftp(id) => self.ssh_close_sftp_tab(id, cx),
        }
    }

    pub fn switch_tab(&mut self, tab: NavTab, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.global_tab = GlobalTab::Workspace;
        if self.active_tab != tab {
            self.active_tab = tab;
            self.page_seq = self.page_seq.wrapping_add(1);
            if tab == NavTab::McpAudit {
                self.reload_audits(cx);
            }
        }
        cx.notify();
    }

    pub fn select_connection(&mut self, id: String, cx: &mut Context<Self>) {
        if self.selected_conn_id.as_deref() != Some(id.as_str()) {
            self.selected_conn_id = Some(id);
            self.inspector_seq = self.inspector_seq.wrapping_add(1);
            cx.notify();
        }
    }

    pub fn open_connection_primary(
        &mut self,
        profile: &ConnectionProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if profile.kind.is_database() {
            self.db_open_tab(profile.alias.clone(), window, cx);
        } else {
            self.ssh_open_terminal_tab(profile.alias.clone(), window, cx);
        }
    }

    // ── Ctrl+K Global Command Palette ────────────────────────────────────────

    pub fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.cmd_palette_open = true;
        self.cmd_palette_seq = self.cmd_palette_seq.wrapping_add(1);
        self.cmd_palette_idx = 0;
        self.cmd_palette_input.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        cx.notify();
    }

    pub fn command_palette_matches(&self, cx: &App) -> Vec<ConnectionProfile> {
        let q = self
            .cmd_palette_input
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();
        self.connections
            .iter()
            .filter(|c| {
                q.is_empty()
                    || c.alias.to_ascii_lowercase().contains(&q)
                    || c.name.to_ascii_lowercase().contains(&q)
                    || c.host.to_ascii_lowercase().contains(&q)
                    || c.kind.display_name().to_ascii_lowercase().contains(&q)
                    || c.tags.iter().any(|t| t.to_ascii_lowercase().contains(&q))
            })
            .take(10)
            .cloned()
            .collect()
    }

    pub fn execute_command_palette_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let matches = self.command_palette_matches(cx);
        let idx = self.cmd_palette_idx.min(matches.len().saturating_sub(1));
        self.cmd_palette_open = false;
        if let Some(prof) = matches.get(idx) {
            self.open_connection_primary(prof, window, cx);
        } else {
            cx.notify();
        }
    }

    // ── Theme & Settings ─────────────────────────────────────────────────────

    pub fn apply_theme_pref(
        &mut self,
        pref: ThemePreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.theme_mode = pref;
        let _ = self.vault.save_settings(&self.settings);
        self.is_dark = resolve_dark_mode(pref);
        sync_gpui_theme(self.is_dark, Some(window), cx);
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

    pub fn set_terminal_theme(&mut self, theme_id: &str, cx: &mut Context<Self>) {
        self.settings.terminal_theme = theme_id.to_string();
        let _ = self.vault.save_settings(&self.settings);
        cx.notify();
    }

    pub fn adjust_terminal_font(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.settings.terminal_font_size = (self.settings.terminal_font_size + delta).clamp(10.0, 22.0);
        let _ = self.vault.save_settings(&self.settings);
        cx.notify();
    }

    pub fn reload_connections(&mut self, cx: &mut Context<Self>) {
        if let Ok(list) = self.vault.list_connections() {
            self.connections = list;
            if self
                .selected_conn_id
                .as_ref()
                .is_some_and(|id| !self.connections.iter().any(|c| &c.id == id))
            {
                self.selected_conn_id = self.connections.first().map(|c| c.id.clone());
            }
            if self.ssh_tunnel_host_alias.is_none() {
                self.ssh_tunnel_host_alias = self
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

    pub fn toggle_favorite_conn(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.vault.toggle_favorite(id).is_ok() {
            self.reload_connections(cx);
        }
    }

    // ── Connection CRUD / Importer / Batch Ping ──────────────────────────────

    pub fn open_new_connection_form(
        &mut self,
        kind: ConnectionKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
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
        self.form.alias.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        self.form.name.update(cx, |s, cx| s.set_value("", window, cx));
        self.form.host.update(cx, |s, cx| {
            s.set_value(if kind == ConnectionKind::Sqlite { "" } else { "127.0.0.1" }, window, cx)
        });
        self.form.port.update(cx, |s, cx| s.set_value(default_port, window, cx));
        self.form.username.update(cx, |s, cx| {
            s.set_value(
                if kind == ConnectionKind::Ssh || kind == ConnectionKind::MySql {
                    "root"
                } else {
                    ""
                },
                window,
                cx,
            )
        });
        self.form.database.update(cx, |s, cx| s.set_value("", window, cx));
        self.form.password.update(cx, |s, cx| s.set_value("", window, cx));
        self.form.key_path.update(cx, |s, cx| s.set_value("", window, cx));
        self.form.passphrase.update(cx, |s, cx| s.set_value("", window, cx));
        self.form.jump_host.update(cx, |s, cx| s.set_value("", window, cx));
        self.form.tags.update(cx, |s, cx| s.set_value("", window, cx));
        self.form.notes.update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    pub fn open_edit_connection_form(
        &mut self,
        profile: &ConnectionProfile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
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
        self.form.database.update(cx, |s, cx| {
            s.set_value(profile.database.clone().unwrap_or_default(), window, cx)
        });
        self.form.password.update(cx, |s, cx| s.set_value("", window, cx));
        self.form.key_path.update(cx, |s, cx| {
            s.set_value(profile.ssh_key_path.clone().unwrap_or_default(), window, cx)
        });
        self.form.passphrase.update(cx, |s, cx| s.set_value("", window, cx));
        self.form.jump_host.update(cx, |s, cx| {
            s.set_value(profile.jump_host_alias.clone().unwrap_or_default(), window, cx)
        });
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

        let existing_fav = self
            .form
            .editing_id
            .as_deref()
            .and_then(|id| self.connections.iter().find(|c| c.id == id))
            .map(|c| c.favorite)
            .unwrap_or(false);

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
            favorite: existing_fav,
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
                self.set_banner(
                    format!("已安全保存凭据「{}」（Windows DPAPI 加密）", saved.alias),
                    false,
                    cx,
                );
            }
            Err(e) => self.set_banner(format!("保存连接失败：{e}"), true, cx),
        }
    }

    pub fn request_delete_connection(
        &mut self,
        profile: ConnectionProfile,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        self.confirm_delete = Some(profile);
        self.confirm_delete_seq = self.confirm_delete_seq.wrapping_add(1);
        cx.notify();
    }

    pub fn execute_confirmed_delete(&mut self, cx: &mut Context<Self>) {
        let Some(conn) = self.confirm_delete.take() else {
            return;
        };
        match self.vault.delete_connection(&conn.id) {
            Ok(_) => {
                let term_ids: Vec<u64> = self
                    .ssh_term_tabs
                    .iter()
                    .filter(|t| t.alias == conn.alias)
                    .map(|t| t.id)
                    .collect();
                for tid in term_ids {
                    self.ssh_close_terminal_tab(tid, cx);
                }
                let db_ids: Vec<u64> = self
                    .db_tabs
                    .iter()
                    .filter(|t| t.alias == conn.alias)
                    .map(|t| t.id)
                    .collect();
                for did in db_ids {
                    self.db_close_tab(did, cx);
                }
                let sftp_ids: Vec<u64> = self
                    .ssh_sftp_tabs
                    .iter()
                    .filter(|t| t.alias == conn.alias)
                    .map(|t| t.id)
                    .collect();
                for sid in sftp_ids {
                    self.ssh_close_sftp_tab(sid, cx);
                }
                if self.selected_conn_id.as_deref() == Some(&conn.id) {
                    self.selected_conn_id = None;
                }
                if self.ssh_tunnel_host_alias.as_deref() == Some(&conn.alias) {
                    self.ssh_tunnel_host_alias = None;
                }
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
        self.context_menu = None;
        self.testing_conn_id = Some(profile.id.clone());
        cx.notify();

        let vault = self.vault.clone();
        let tunnels = self.tunnels.clone();
        let rt = self.rt.clone();
        let timeout = Duration::from_secs(self.settings.query_timeout_secs.min(10));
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

    /// Concurrently test reachability/latency of a batch of connections.
    pub fn batch_test_connections(&mut self, profiles: Vec<ConnectionProfile>, cx: &mut Context<Self>) {
        if self.batch_pinging || profiles.is_empty() {
            return;
        }
        let batch: Vec<ConnectionProfile> = profiles.into_iter().take(20).collect();
        let total = batch.len();
        self.batch_pinging = true;
        self.set_banner(format!("正在并发测活 {total} 个连接..."), false, cx);

        let vault = self.vault.clone();
        let tunnels = self.tunnels.clone();
        let rt = self.rt.clone();
        let (tx, rx) = async_channel::unbounded::<(String, Option<u64>)>();

        rt.spawn(async move {
            let mut handles = Vec::new();
            for prof in batch {
                let v = vault.clone();
                let t = tunnels.clone();
                let tx_c = tx.clone();
                handles.push(tokio::spawn(async move {
                    let timeout = Duration::from_secs(6);
                    let res = match prof.kind {
                        ConnectionKind::Ssh => test_ssh_connection(&v, &prof, timeout).await.ok(),
                        _ => test_db_connection(&v, &t, &prof, timeout).await.ok(),
                    };
                    let _ = v.update_latency(&prof.id, res);
                    let _ = tx_c.send((prof.id, res)).await;
                }));
            }
            for h in handles {
                let _ = h.await;
            }
        });

        cx.spawn(async move |this, cx| {
            let mut ok_cnt = 0usize;
            while let Ok((_id, lat)) = rx.recv().await {
                if lat.is_some() {
                    ok_cnt += 1;
                }
                let _ = this.update(cx, |app, cx| {
                    app.reload_connections(cx);
                });
            }
            let _ = this.update(cx, |app, cx| {
                app.batch_pinging = false;
                app.set_banner(
                    format!("批量测活完成：{ok_cnt}/{total} 个连接可用"),
                    ok_cnt == 0,
                    cx,
                );
            });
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
            format!("本机配置导入完成：新增 {imported} 条，跳过重复 {skipped} 条（默认策略「仅只读」）"),
            false,
            cx,
        );
    }

    // ── Multi-Tab Database Studio ────────────────────────────────────────────

    pub fn db_open_tab(&mut self, alias: String, window: &mut Window, cx: &mut Context<Self>) {
        // Reuse existing DB tab if already open
        if let Some(existing) = self.db_tabs.iter().find(|t| t.alias == alias) {
            let id = existing.id;
            self.switch_global_tab(GlobalTab::Database(id), window, cx);
            return;
        }
        let Some(profile) = self.connections.iter().find(|c| c.alias == alias).cloned() else {
            return;
        };

        let tab_id = self.next_tab_id;
        self.next_tab_id += 1;

        let default_sql = match profile.kind {
            ConnectionKind::Redis => "INFO server",
            _ => "SELECT 1;",
        };

        let table_filter = cx.new(|cx| InputState::new(window, cx).placeholder("筛选表 / Key..."));
        let result_filter = cx.new(|cx| InputState::new(window, cx).placeholder("结果内关键字过滤..."));
        let query_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(6)
                .default_value(default_sql)
                .placeholder("输入 SQL 语句或 Redis 命令（按 Ctrl+Enter 立即执行）")
        });
        let _query_sub = cx.subscribe_in(&query_input, window, move |this, _, ev, _, cx| {
            if matches!(ev, InputEvent::PressEnter { secondary: true, .. }) {
                this.db_run_query_in_tab(tab_id, cx);
            }
        });

        self.db_tabs.push(DbWorkspaceTab {
            id: tab_id,
            alias: alias.clone(),
            databases: Vec::new(),
            selected_database: profile.database.clone(),
            tables: Vec::new(),
            selected_table: None,
            table_desc: None,
            table_filter,
            query_input,
            result_filter,
            running: false,
            result: None,
            error: None,
            selected_cell: None,
            result_seq: 1,
            _query_sub,
        });

        self.global_tab = GlobalTab::Database(tab_id);
        self.page_seq = self.page_seq.wrapping_add(1);
        self.db_load_schema_in_tab(tab_id, cx);
    }

    pub fn db_close_tab(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        self.db_tabs.retain(|t| t.id != tab_id);
        if self.global_tab == GlobalTab::Database(tab_id) {
            self.global_tab = GlobalTab::Workspace;
            self.page_seq = self.page_seq.wrapping_add(1);
        }
        cx.notify();
    }

    pub fn db_load_schema_in_tab(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        let Some(alias) = self
            .db_tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.alias.clone())
        else {
            return;
        };
        let Some(profile) = self.connections.iter().find(|c| c.alias == alias).cloned() else {
            return;
        };
        if let Some(tab) = self.db_tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.error = None;
        }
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
            let active_db = profile.database.clone().or_else(|| dbs.first().cloned());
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
                    if let Some(tab) = app.db_tabs.iter_mut().find(|t| t.id == tab_id) {
                        tab.databases = dbs;
                        if tab.selected_database.is_none() {
                            tab.selected_database = active_db;
                        }
                        match tables_res {
                            Ok(t) => tab.tables = t,
                            Err(e) => tab.error = Some(format!("加载表结构失败：{e}")),
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn db_select_database_in_tab(
        &mut self,
        tab_id: u64,
        db_name: String,
        cx: &mut Context<Self>,
    ) {
        let Some(alias) = self
            .db_tabs
            .iter_mut()
            .find(|t| t.id == tab_id)
            .map(|t| {
                t.selected_database = Some(db_name.clone());
                t.alias.clone()
            })
        else {
            return;
        };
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
                    if let Some(tab) = app.db_tabs.iter_mut().find(|t| t.id == tab_id) {
                        match res {
                            Ok(t) => {
                                tab.tables = t;
                                tab.error = None;
                            }
                            Err(e) => tab.error = Some(format!("切换库失败：{e}")),
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Clicking a table/key loads its schema AND immediately runs a safe LIMIT 100 preview query!
    pub fn db_preview_table_in_tab(
        &mut self,
        tab_id: u64,
        table_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((alias, db, query_input)) = self
            .db_tabs
            .iter_mut()
            .find(|t| t.id == tab_id)
            .map(|t| {
                t.selected_table = Some(table_name.clone());
                (t.alias.clone(), t.selected_database.clone(), t.query_input.clone())
            })
        else {
            return;
        };
        let Some(profile) = self.connections.iter().find(|c| c.alias == alias).cloned() else {
            return;
        };

        let quick_q = match profile.kind {
            ConnectionKind::Redis => format!("GET {table_name}"),
            ConnectionKind::MySql => format!("SELECT * FROM `{table_name}` LIMIT 100;"),
            _ => format!("SELECT * FROM {table_name} LIMIT 100;"),
        };
        query_input.update(cx, |s, cx| s.set_value(quick_q, window, cx));

        // Load schema/DDL asynchronously
        let vault = self.vault.clone();
        let tunnels = self.tunnels.clone();
        let rt = self.rt.clone();
        let timeout = Duration::from_secs(self.settings.query_timeout_secs);
        let (tx, rx) = async_channel::bounded(1);

        let tn_c = table_name.clone();
        rt.spawn(async move {
            let desc = describe_table(&vault, &tunnels, &profile, db.as_deref(), &tn_c, timeout).await;
            let _ = tx.send(desc).await;
        });

        cx.spawn(async move |this, cx| {
            if let Ok(Ok(d)) = rx.recv().await {
                let _ = this.update(cx, |app, cx| {
                    if let Some(tab) = app.db_tabs.iter_mut().find(|t| t.id == tab_id) {
                        tab.table_desc = Some(d);
                    }
                    cx.notify();
                });
            }
        })
        .detach();

        // Also run preview query immediately for 1-click data inspection!
        self.db_run_query_in_tab(tab_id, cx);
    }

    pub fn db_run_query_in_tab(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        let Some((alias, db, sql)) = self.db_tabs.iter().find(|t| t.id == tab_id).map(|t| {
            (
                t.alias.clone(),
                t.selected_database.clone(),
                t.query_input.read(cx).value().trim().to_string(),
            )
        }) else {
            return;
        };
        if sql.is_empty() {
            return;
        }
        let Some(profile) = self.connections.iter().find(|c| c.alias == alias).cloned() else {
            return;
        };

        if let Some(tab) = self.db_tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.running = true;
            tab.error = None;
            tab.selected_cell = None;
        }
        cx.notify();

        let vault = self.vault.clone();
        let tunnels = self.tunnels.clone();
        let rt = self.rt.clone();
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
                            if let Some(tab) = app.db_tabs.iter_mut().find(|t| t.id == tab_id) {
                                tab.running = false;
                                tab.result = Some(qr);
                                tab.result_seq = tab.result_seq.wrapping_add(1);
                            }
                            app.reload_audits(cx);
                        }
                        Err(e) => {
                            let _ = app.vault.record_query_history(&alias, &sql, 0, None, false);
                            if let Some(tab) = app.db_tabs.iter_mut().find(|t| t.id == tab_id) {
                                tab.running = false;
                                tab.error = Some(e.to_string());
                            }
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn db_copy_cell(&mut self, tab_id: u64, row: usize, col: usize, cx: &mut Context<Self>) {
        let val = self
            .db_tabs
            .iter()
            .find(|t| t.id == tab_id)
            .and_then(|t| t.result.as_ref())
            .and_then(|qr| qr.rows.get(row))
            .and_then(|r| r.get(col))
            .cloned()
            .flatten()
            .unwrap_or_else(|| "NULL".into());
        cx.write_to_clipboard(ClipboardItem::new_string(val));
        self.set_banner("已复制单元格内容", false, cx);
    }

    pub fn db_copy_row_json(&mut self, tab_id: u64, row: usize, cx: &mut Context<Self>) {
        let json_str = self
            .db_tabs
            .iter()
            .find(|t| t.id == tab_id)
            .and_then(|t| t.result.as_ref())
            .and_then(|qr| {
                let r = qr.rows.get(row)?;
                let mut map = serde_json::Map::new();
                for (c, v) in qr.columns.iter().zip(r.iter()) {
                    map.insert(
                        c.name.clone(),
                        match v {
                            Some(s) => serde_json::Value::String(s.clone()),
                            None => serde_json::Value::Null,
                        },
                    );
                }
                serde_json::to_string_pretty(&serde_json::Value::Object(map)).ok()
            });
        if let Some(s) = json_str {
            cx.write_to_clipboard(ClipboardItem::new_string(s));
            self.set_banner("已复制整行 JSON", false, cx);
        }
    }

    pub fn db_copy_csv(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        let csv = self
            .db_tabs
            .iter()
            .find(|t| t.id == tab_id)
            .and_then(|t| t.result.as_ref())
            .map(|qr| {
                let mut out = String::new();
                let hdr: Vec<String> = qr.columns.iter().map(|c| csv_escape(&c.name)).collect();
                out.push_str(&hdr.join(","));
                out.push('\n');
                for row in &qr.rows {
                    let cells: Vec<String> = row
                        .iter()
                        .map(|v| csv_escape(v.as_deref().unwrap_or("")))
                        .collect();
                    out.push_str(&cells.join(","));
                    out.push('\n');
                }
                out
            });
        if let Some(s) = csv {
            cx.write_to_clipboard(ClipboardItem::new_string(s));
            self.set_banner("已复制查询结果 CSV 到剪贴板", false, cx);
        }
    }

    // ── SSH Real Terminal / SFTP / Tunnels ───────────────────────────────────

    pub fn ssh_open_terminal_tab(
        &mut self,
        alias: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        let Some(profile) = self.connections.iter().find(|c| c.alias == alias).cloned() else {
            return;
        };
        if profile.ssh_auth_kind == SshAuthKind::Password && !profile.has_password {
            self.open_ssh_password_prompt(&profile, false, window, cx);
            return;
        }
        self.ssh_launch_terminal_tab_with_pw(profile, None, window, cx);
    }

    pub fn open_ssh_password_prompt(
        &mut self,
        profile: &ConnectionProfile,
        open_sftp: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pw_input = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("输入 SSH 登录密码（按 Enter 立即连接）")
        });
        // Auto-focus password box immediately so user can blind-type + Enter!
        pw_input.update(cx, |s, cx| s.focus(window, cx));
        let sub = cx.subscribe_in(&pw_input, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.submit_ssh_password_prompt(window, cx);
            }
        });
        self.ssh_pw_prompt = Some(SshPasswordPrompt {
            alias: profile.alias.clone(),
            username: profile.username.clone(),
            endpoint: profile.endpoint_display(),
            open_sftp,
            remember_dpapi: true,
            password_input: pw_input,
            _sub: sub,
        });
        self.ssh_pw_seq = self.ssh_pw_seq.wrapping_add(1);
        cx.notify();
    }

    pub fn submit_ssh_password_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.ssh_pw_prompt.take() else {
            return;
        };
        let pw = prompt.password_input.read(cx).value().to_string();
        if pw.is_empty() {
            self.set_banner("密码不能为空", true, cx);
            return;
        }
        let Some(profile) = self
            .connections
            .iter()
            .find(|c| c.alias == prompt.alias)
            .cloned()
        else {
            return;
        };

        let runtime_pw = if prompt.remember_dpapi {
            if let Err(e) = self.vault.upsert_connection(
                profile.clone(),
                Some(ConnectionSecretInput {
                    password: Some(pw.clone()),
                    ..Default::default()
                }),
            ) {
                self.set_banner(format!("保存密码失败：{e}"), true, cx);
                return;
            }
            self.reload_connections(cx);
            None
        } else {
            Some(pw)
        };

        let fresh_profile = self
            .connections
            .iter()
            .find(|c| c.alias == prompt.alias)
            .cloned()
            .unwrap_or(profile);

        if prompt.open_sftp {
            self.ssh_launch_sftp_tab(fresh_profile.alias, window, cx);
        } else {
            self.ssh_launch_terminal_tab_with_pw(fresh_profile, runtime_pw, window, cx);
        }
    }

    fn ssh_launch_terminal_tab_with_pw(
        &mut self,
        profile: ConnectionProfile,
        password_override: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab_id = self.next_tab_id;
        self.next_tab_id += 1;

        let focus_handle = cx.focus_handle();
        let mut emulator = TerminalEmulator::new(36, 120);
        emulator.push_system_line(&format!(
            "Connecting to {} ({}@{}:{}) ...",
            profile.alias, profile.username, profile.host, profile.port
        ));

        self.ssh_term_tabs.push(SshTerminalTab {
            id: tab_id,
            alias: profile.alias.clone(),
            connecting: true,
            session: None,
            emulator,
            selection: None,
            last_activity: Instant::now(),
            focus_handle: focus_handle.clone(),
            last_size_px: Rc::new(Cell::new((36, 120))),
            canvas_origin: Rc::new(Cell::new((0.0, 0.0))),
        });
        self.global_tab = GlobalTab::Terminal(tab_id);
        self.page_seq = self.page_seq.wrapping_add(1);
        focus_handle.focus(window, cx);
        cx.notify();

        self.ssh_spawn_terminal_into_tab(tab_id, profile, password_override, cx);
    }

    pub fn ssh_resize_terminal_tab(
        &mut self,
        tab_id: u64,
        rows: u16,
        cols: u16,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.ssh_term_tabs.iter_mut().find(|t| t.id == tab_id) {
            if tab.emulator.resize(rows, cols) {
                tab.selection = None;
                if let Some(sess) = &tab.session {
                    sess.resize(cols as u32, rows as u32);
                }
                cx.notify();
            }
        }
    }

    pub fn ssh_copy_terminal_selection(&mut self, tab_id: u64, cx: &mut Context<Self>) -> bool {
        let text = self
            .ssh_term_tabs
            .iter()
            .find(|t| t.id == tab_id)
            .and_then(|t| {
                let sel = t.selection.filter(|s| !s.is_empty())?;
                let extracted = t.emulator.extract_selection(sel);
                (!extracted.is_empty()).then_some(extracted)
            });
        if let Some(txt) = text {
            cx.write_to_clipboard(ClipboardItem::new_string(txt));
            true
        } else {
            false
        }
    }

    pub fn ssh_paste_clipboard(
        &mut self,
        tab_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        let Some(text) = item.text() else {
            return;
        };
        if let Some(tab) = self.ssh_term_tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.focus_handle.focus(window, cx);
            tab.emulator.reset_scroll();
            tab.last_activity = Instant::now();
            if let Some(sess) = &tab.session {
                let norm = text.replace("\r\n", "\r");
                if tab.emulator.bracketed_paste() {
                    let mut wrapped = Vec::with_capacity(norm.len() + 12);
                    wrapped.extend_from_slice(b"\x1b[200~");
                    wrapped.extend_from_slice(norm.as_bytes());
                    wrapped.extend_from_slice(b"\x1b[201~");
                    sess.send_bytes(wrapped);
                } else {
                    sess.send_text(&norm);
                }
            }
        }
    }

    pub fn ssh_reconnect_terminal_tab(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        let Some(alias) = self
            .ssh_term_tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.alias.clone())
        else {
            return;
        };
        let Some(profile) = self.connections.iter().find(|c| c.alias == alias).cloned() else {
            return;
        };
        if let Some(tab) = self.ssh_term_tabs.iter_mut().find(|t| t.id == tab_id) {
            if let Some(prev) = tab.session.take() {
                prev.close();
            }
            tab.connecting = true;
            tab.selection = None;
            tab.emulator
                .push_system_line(&format!("Reconnecting to {} ...", profile.alias));
        }
        cx.notify();
        self.ssh_spawn_terminal_into_tab(tab_id, profile, None, cx);
    }

    fn ssh_spawn_terminal_into_tab(
        &mut self,
        tab_id: u64,
        profile: ConnectionProfile,
        password_override: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let (init_cols, init_rows) = self
            .ssh_term_tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| (t.emulator.cols as u32, t.emulator.rows as u32))
            .unwrap_or((120, 36));
        let vault = self.vault.clone();
        let rt = self.rt.clone();
        let timeout = Duration::from_secs(self.settings.query_timeout_secs);
        let (ready_tx, ready_rx) = async_channel::bounded(1);
        let (evt_tx, evt_rx) = async_channel::unbounded::<PtyEvent>();

        rt.spawn(async move {
            match InteractiveSshSession::spawn(
                &vault,
                &profile,
                password_override,
                init_cols,
                init_rows,
                timeout,
            )
            .await
            {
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

        // Native 0ms coalescing reader: drains all ready PTY chunks per wake so typing & streaming are instantaneous
        cx.spawn(async move |this, cx| {
            if let Ok(res) = ready_rx.recv().await {
                let ok = this
                    .update(cx, |app, cx| {
                        let Some(tab) = app.ssh_term_tabs.iter_mut().find(|t| t.id == tab_id)
                        else {
                            if let Ok(sess) = res {
                                sess.close();
                            }
                            return false;
                        };
                        tab.connecting = false;
                        match res {
                            Ok(sess) => {
                                sess.resize(tab.emulator.cols as u32, tab.emulator.rows as u32);
                                tab.session = Some(sess);
                                cx.notify();
                                true
                            }
                            Err(e) => {
                                tab.emulator.push_system_line(&format!("Connection failed: {e}"));
                                cx.notify();
                                false
                            }
                        }
                    })
                    .unwrap_or(false);

                if ok {
                    while let Ok(first_ev) = evt_rx.recv().await {
                        let mut batch = vec![first_ev];
                        while let Ok(more) = evt_rx.try_recv() {
                            batch.push(more);
                            if batch.len() >= 32 {
                                break;
                            }
                        }
                        let keep = this
                            .update(cx, |app, cx| {
                                let Some(tab) =
                                    app.ssh_term_tabs.iter_mut().find(|t| t.id == tab_id)
                                else {
                                    return false;
                                };
                                let mut alive = true;
                                for ev in batch {
                                    match ev {
                                        PtyEvent::Data(bytes) => {
                                            tab.emulator.feed(&bytes);
                                            tab.last_activity = Instant::now();
                                        }
                                        PtyEvent::Closed(reason) => {
                                            tab.session = None;
                                            tab.emulator.push_system_line(&format!(
                                                "[Session closed: {reason}]"
                                            ));
                                            alive = false;
                                        }
                                    }
                                }
                                app.cursor_blink_on = true;
                                cx.notify();
                                alive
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

    pub fn ssh_close_terminal_tab(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        if let Some(pos) = self.ssh_term_tabs.iter().position(|t| t.id == tab_id) {
            let tab = self.ssh_term_tabs.remove(pos);
            if let Some(sess) = tab.session {
                sess.close();
            }
        }
        if self.global_tab == GlobalTab::Terminal(tab_id) {
            self.global_tab = GlobalTab::Workspace;
            self.page_seq = self.page_seq.wrapping_add(1);
        }
        cx.notify();
    }

    pub fn ssh_open_sftp_tab(
        &mut self,
        alias: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.context_menu = None;
        let Some(profile) = self.connections.iter().find(|c| c.alias == alias).cloned() else {
            return;
        };
        if profile.ssh_auth_kind == SshAuthKind::Password && !profile.has_password {
            self.open_ssh_password_prompt(&profile, true, window, cx);
            return;
        }
        self.ssh_launch_sftp_tab(alias, window, cx);
    }

    fn ssh_launch_sftp_tab(
        &mut self,
        alias: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(existing) = self.ssh_sftp_tabs.iter().find(|t| t.alias == alias) {
            let id = existing.id;
            self.switch_global_tab(GlobalTab::Sftp(id), window, cx);
            return;
        }

        let tab_id = self.next_tab_id;
        self.next_tab_id += 1;
        let path_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(".")
                .placeholder("远端目录路径，例如 /var/log 或 .")
        });
        let editor_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(14)
                .placeholder("点击左侧 SFTP 文件预览或编辑文本内容...")
        });

        self.ssh_sftp_tabs.push(SshSftpTab {
            id: tab_id,
            alias,
            path_input,
            entries: Vec::new(),
            loading: false,
            selected_file: None,
            editor_input,
            error: None,
        });
        self.global_tab = GlobalTab::Sftp(tab_id);
        self.page_seq = self.page_seq.wrapping_add(1);
        self.sftp_refresh_tab(tab_id, cx);
    }

    pub fn ssh_close_sftp_tab(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        self.ssh_sftp_tabs.retain(|t| t.id != tab_id);
        if self.global_tab == GlobalTab::Sftp(tab_id) {
            self.global_tab = GlobalTab::Workspace;
            self.page_seq = self.page_seq.wrapping_add(1);
        }
        cx.notify();
    }

    pub fn launch_external_terminal(&mut self, profile: &ConnectionProfile, cx: &mut Context<Self>) {
        self.context_menu = None;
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

    pub fn sftp_refresh_tab(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        let Some(idx) = self.ssh_sftp_tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        let alias = self.ssh_sftp_tabs[idx].alias.clone();
        let dir = self.ssh_sftp_tabs[idx]
            .path_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        let Some(profile) = self.connections.iter().find(|c| c.alias == alias).cloned() else {
            return;
        };
        self.ssh_sftp_tabs[idx].loading = true;
        self.ssh_sftp_tabs[idx].error = None;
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
                    if let Some(tab) = app.ssh_sftp_tabs.iter_mut().find(|t| t.id == tab_id) {
                        tab.loading = false;
                        match res {
                            Ok(entries) => tab.entries = entries,
                            Err(e) => tab.error = Some(e.to_string()),
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn sftp_open_file_in_tab(
        &mut self,
        tab_id: u64,
        remote_path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(idx) = self.ssh_sftp_tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        let alias = self.ssh_sftp_tabs[idx].alias.clone();
        let editor = self.ssh_sftp_tabs[idx].editor_input.clone();
        let Some(profile) = self.connections.iter().find(|c| c.alias == alias).cloned() else {
            return;
        };
        self.ssh_sftp_tabs[idx].selected_file = Some(remote_path.clone());
        self.ssh_sftp_tabs[idx].loading = true;
        cx.notify();

        let vault = self.vault.clone();
        let rt = self.rt.clone();
        let timeout = Duration::from_secs(self.settings.query_timeout_secs);
        let (tx, rx) = async_channel::bounded(1);

        rt.spawn(async move {
            let res = sftp_read_text(&vault, &profile, &remote_path, 128 * 1024, timeout).await;
            let _ = tx.send(res).await;
        });

        let win_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.recv().await {
                let _ = this.update(cx, |app, cx| {
                    if let Some(tab) = app.ssh_sftp_tabs.iter_mut().find(|t| t.id == tab_id) {
                        tab.loading = false;
                        match res {
                            Ok((text, truncated)) => {
                                let _ = win_handle.update(cx, |_, window, cx| {
                                    editor.update(cx, |s, cx| s.set_value(text, window, cx));
                                });
                                if truncated {
                                    app.set_banner("文件较大，仅加载前 128 KB 预览", false, cx);
                                }
                            }
                            Err(e) => tab.error = Some(format!("读取失败：{e}")),
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn sftp_save_tab_file(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        let Some(idx) = self.ssh_sftp_tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        let alias = self.ssh_sftp_tabs[idx].alias.clone();
        let Some(remote_path) = self.ssh_sftp_tabs[idx].selected_file.clone() else {
            return;
        };
        let content = self.ssh_sftp_tabs[idx].editor_input.read(cx).value().to_string();
        let Some(profile) = self.connections.iter().find(|c| c.alias == alias).cloned() else {
            return;
        };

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
        let Some(ssh_alias) = self.ssh_tunnel_host_alias.clone() else {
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
                            format!(
                                "隧道已建立：{} → {}:{}",
                                info.local_addr, info.remote_host, info.remote_port
                            ),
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

    pub fn resolve_approval(
        &mut self,
        req_id: String,
        outcome: ApprovalOutcome,
        cx: &mut Context<Self>,
    ) {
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
        self.settings.update_proxy_url =
            self.set_update_proxy.read(cx).value().trim().to_string();
        match self.vault.save_settings(&self.settings) {
            Ok(_) => self.set_banner("设置已保存", false, cx),
            Err(e) => self.set_banner(format!("保存设置失败：{e}"), true, cx),
        }
    }

    // ── Auto-Updater Actions ─────────────────────────────────────────────────

    pub fn check_updates_async(&mut self, silent: bool, cx: &mut Context<Self>) {
        if matches!(
            self.update_phase,
            UpdatePhase::Checking | UpdatePhase::Downloading { .. }
        ) {
            return;
        }
        if !silent {
            self.update_phase = UpdatePhase::Checking;
            self.update_banner_dismissed = false;
            cx.notify();
        }

        let mode = self.install_mode.clone();
        let proxy = self.settings.update_proxy_url.clone();
        let rt = self.rt.clone();
        let (tx, rx) = async_channel::bounded(1);

        rt.spawn(async move {
            let res = check_for_updates(&mode, &proxy).await;
            let _ = tx.send(res).await;
        });

        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.recv().await {
                let _ = this.update(cx, |app, cx| match res {
                    Ok(Some(info)) => {
                        app.update_banner_dismissed = false;
                        app.update_phase = UpdatePhase::Available(info);
                        cx.notify();
                    }
                    Ok(None) => {
                        let ts = chrono::Local::now().format("%H:%M:%S").to_string();
                        app.update_phase = UpdatePhase::UpToDate { checked_at: ts };
                        if !silent {
                            app.set_banner(
                                format!("当前已是最新版本 (v{CURRENT_VERSION})"),
                                false,
                                cx,
                            );
                        } else {
                            cx.notify();
                        }
                    }
                    Err(e) => {
                        if !silent {
                            app.update_phase = UpdatePhase::Error(e.to_string());
                            app.set_banner(format!("检查更新失败：{e}"), true, cx);
                        }
                    }
                });
            }
        })
        .detach();
    }

    pub fn start_update_download(&mut self, cx: &mut Context<Self>) {
        let info = match &self.update_phase {
            UpdatePhase::Available(i) => i.clone(),
            _ => return,
        };
        let total_hint = info.total_bytes;
        self.update_banner_dismissed = false;
        self.update_phase = UpdatePhase::Downloading {
            info: info.clone(),
            downloaded: 0,
            total: total_hint,
        };
        cx.notify();

        let proxy = self.settings.update_proxy_url.clone();
        let rt = self.rt.clone();
        let (tx, rx) = async_channel::unbounded::<DownloadProgress>();
        let info_dl = info.clone();

        rt.spawn(async move {
            download_update(&info_dl, &proxy, tx).await;
        });

        cx.spawn(async move |this, cx| {
            while let Ok(ev) = rx.recv().await {
                let keep = this
                    .update(cx, |app, cx| match ev {
                        DownloadProgress::Bytes { downloaded, total } => {
                            app.update_phase = UpdatePhase::Downloading {
                                info: info.clone(),
                                downloaded,
                                total,
                            };
                            cx.notify();
                            true
                        }
                        DownloadProgress::Done {
                            file_path,
                            verified_sha256,
                        } => {
                            app.update_phase = UpdatePhase::ReadyToInstall {
                                info: info.clone(),
                                file_path,
                                verified_sha256,
                            };
                            app.set_banner(
                                format!(
                                    "Keystone v{} 下载完成{}，点击「立即重启并更新」即可完成升级",
                                    info.version,
                                    if verified_sha256 {
                                        "（SHA-256 校验通过）"
                                    } else {
                                        ""
                                    }
                                ),
                                false,
                                cx,
                            );
                            false
                        }
                        DownloadProgress::Failed(err) => {
                            app.update_phase = UpdatePhase::Error(err.clone());
                            app.set_banner(format!("下载更新失败：{err}"), true, cx);
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn install_ready_update(&mut self, cx: &mut Context<Self>) {
        let (file_path, is_installer) = match &self.update_phase {
            UpdatePhase::ReadyToInstall {
                info, file_path, ..
            } => (file_path.clone(), info.is_installer),
            _ => return,
        };
        match launch_update_and_prepare_exit(&self.install_mode, &file_path, is_installer) {
            Ok(()) => {
                // Exit cleanly so NSIS silent upgrader / portable swapper can overwrite & relaunch
                cx.quit();
            }
            Err(e) => {
                self.set_banner(format!("启动更新安装失败：{e}"), true, cx);
            }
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

fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}
