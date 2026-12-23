use std::collections::BTreeSet;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use keystone_vault::{
    ConnectionKind, ConnectionProfile, EnvTag, McpPolicy, SshAuthKind, SshExecMode,
};

use crate::app::{ContextMenuTarget, GlobalTab, KeystoneApp, VaultViewMode};
use crate::motion::{
    animate_f32, breathing_dot, ease_enter, ease_move, ease_out, progress_sweep_bar,
};
use crate::theme::ArgusPalette;
use crate::views::{pill_badge, section_card};

impl KeystoneApp {
    /// Unified Vaults page merging DB & SSH assets with Table/Card views,
    /// Favorites, Tag filter pills, Batch Ping, double-click launch & right-click menu.
    pub fn render_vaults(
        &self,
        p: &ArgusPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let reduced = self.is_reduced_motion(cx);
        let insp_w = animate_f32(
            "conn-inspector-width",
            if self.show_inspector { 348.0 } else { 0.0 },
            240,
            ease_move,
            reduced,
            window,
            cx,
        );
        let insp_op = animate_f32(
            "conn-inspector-opacity",
            if self.show_inspector { 1.0 } else { 0.0 },
            190,
            ease_out,
            reduced,
            window,
            cx,
        );

        let mut tag_set = BTreeSet::new();
        for c in &self.connections {
            for t in &c.tags {
                tag_set.insert(t.clone());
            }
        }
        let all_tags: Vec<String> = tag_set.into_iter().take(8).collect();

        let search_kw = self
            .vault_search
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();

        let filtered: Vec<ConnectionProfile> = self
            .connections
            .iter()
            .filter(|c| {
                if let Some(k) = self.kind_filter {
                    if c.kind != k {
                        return false;
                    }
                }
                if self.vault_favorites_only && !c.favorite {
                    return false;
                }
                if let Some(tf) = &self.vault_tag_filter {
                    if !c.tags.iter().any(|t| t.eq_ignore_ascii_case(tf)) {
                        return false;
                    }
                }
                if !search_kw.is_empty() {
                    let hit = c.alias.to_ascii_lowercase().contains(&search_kw)
                        || c.name.to_ascii_lowercase().contains(&search_kw)
                        || c.host.to_ascii_lowercase().contains(&search_kw)
                        || c.username.to_ascii_lowercase().contains(&search_kw)
                        || c.tags
                            .iter()
                            .any(|t| t.to_ascii_lowercase().contains(&search_kw));
                    if !hit {
                        return false;
                    }
                }
                true
            })
            .cloned()
            .collect();

        let filter_pills: &[(Option<ConnectionKind>, &str)] = &[
            (None, "全部"),
            (Some(ConnectionKind::Ssh), "SSH"),
            (Some(ConnectionKind::MySql), "MySQL"),
            (Some(ConnectionKind::Postgres), "PostgreSQL"),
            (Some(ConnectionKind::Sqlite), "SQLite"),
            (Some(ConnectionKind::Redis), "Redis"),
        ];

        let filtered_for_ping = filtered.clone();
        let any_busy = self.testing_conn_id.is_some() || self.batch_pinging;

        div()
            .size_full()
            .flex()
            .flex_row()
            .min_h_0()
            // Left: Main Vaults Workspace (Table or Termius Card Grid)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    // Primary 48px Argus Toolbar
                    .child(
                        div()
                            .h(px(48.))
                            .px_4()
                            .border_b_1()
                            .border_color(p.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .children(filter_pills.iter().enumerate().map(|(i, (k, lbl))| {
                                        let active = self.kind_filter == *k;
                                        let kind_val = *k;
                                        div()
                                            .id(("kind-pill", i))
                                            .px_2p5()
                                            .py_1()
                                            .rounded(px(6.))
                                            .cursor_pointer()
                                            .bg(if active { p.accent_soft } else { p.layer })
                                            .border_1()
                                            .border_color(if active {
                                                Hsla::from(p.accent)
                                            } else {
                                                p.border
                                            })
                                            .text_size(px(12.))
                                            .text_color(if active { p.accent } else { p.ink_2 })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.kind_filter = kind_val;
                                                cx.notify();
                                            }))
                                            .child(*lbl)
                                    }))
                                    // Favorites toggle pill
                                    .child(
                                        div()
                                            .id("vault-fav-only-pill")
                                            .ml_1()
                                            .px_2p5()
                                            .py_1()
                                            .rounded(px(6.))
                                            .cursor_pointer()
                                            .bg(if self.vault_favorites_only {
                                                p.warn_soft
                                            } else {
                                                p.layer
                                            })
                                            .border_1()
                                            .border_color(if self.vault_favorites_only {
                                                Hsla::from(p.warn)
                                            } else {
                                                p.border
                                            })
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .text_size(px(12.))
                                            .text_color(if self.vault_favorites_only {
                                                p.warn
                                            } else {
                                                p.ink_2
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.vault_favorites_only =
                                                    !this.vault_favorites_only;
                                                cx.notify();
                                            }))
                                            .child(
                                                Icon::new(if self.vault_favorites_only {
                                                    IconName::StarFill
                                                } else {
                                                    IconName::Star
                                                })
                                                .size(px(12.))
                                                .text_color(if self.vault_favorites_only {
                                                    p.warn
                                                } else {
                                                    p.ink_3
                                                }),
                                            )
                                            .child("仅收藏"),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    // Segmented View Mode Switch (Table / Cards)
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .p(px(2.))
                                            .rounded(px(6.))
                                            .bg(p.layer)
                                            .border_1()
                                            .border_color(p.border)
                                            .child(
                                                div()
                                                    .id("vault-mode-table")
                                                    .px_2()
                                                    .py(px(3.))
                                                    .rounded(px(4.))
                                                    .cursor_pointer()
                                                    .bg(if self.vault_view_mode
                                                        == VaultViewMode::Table
                                                    {
                                                        p.accent_soft
                                                    } else {
                                                        hsla(0., 0., 0., 0.)
                                                    })
                                                    .text_size(px(11.5))
                                                    .text_color(if self.vault_view_mode
                                                        == VaultViewMode::Table
                                                    {
                                                        p.accent
                                                    } else {
                                                        p.ink_2
                                                    })
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.vault_view_mode = VaultViewMode::Table;
                                                        cx.notify();
                                                    }))
                                                    .child("表格"),
                                            )
                                            .child(
                                                div()
                                                    .id("vault-mode-cards")
                                                    .px_2()
                                                    .py(px(3.))
                                                    .rounded(px(4.))
                                                    .cursor_pointer()
                                                    .bg(if self.vault_view_mode
                                                        == VaultViewMode::Cards
                                                    {
                                                        p.accent_soft
                                                    } else {
                                                        hsla(0., 0., 0., 0.)
                                                    })
                                                    .text_size(px(11.5))
                                                    .text_color(if self.vault_view_mode
                                                        == VaultViewMode::Cards
                                                    {
                                                        p.accent
                                                    } else {
                                                        p.ink_2
                                                    })
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.vault_view_mode = VaultViewMode::Cards;
                                                        cx.notify();
                                                    }))
                                                    .child("卡片"),
                                            ),
                                    )
                                    .child(
                                        Button::new("vault-batch-ping")
                                            .small()
                                            .icon(IconName::RefreshCw)
                                            .label(if self.batch_pinging {
                                                "测活中..."
                                            } else {
                                                "批量测活"
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.batch_test_connections(
                                                    filtered_for_ping.clone(),
                                                    cx,
                                                );
                                            })),
                                    )
                                    .child(
                                        Button::new("conn-import-btn")
                                            .small()
                                            .label("导入配置")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.open_import_modal(cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("conn-new-btn")
                                            .primary()
                                            .small()
                                            .label("+ 新建连接")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_new_connection_form(
                                                    this.kind_filter
                                                        .unwrap_or(ConnectionKind::Ssh),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    ),
                            ),
                    )
                    // Secondary Search + Tag Filter Strip
                    .child(
                        div()
                            .px_4()
                            .py_2()
                            .bg(p.surface_subtle)
                            .border_b_1()
                            .border_color(p.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .text_color(p.ink_3)
                                            .mr_1()
                                            .child(format!("共 {} 项", filtered.len())),
                                    )
                                    .when(!all_tags.is_empty(), |el| {
                                        el.child({
                                            let active = self.vault_tag_filter.is_none();
                                            div()
                                                .id("vtag-all")
                                                .px_2()
                                                .py(px(2.))
                                                .rounded(px(5.))
                                                .cursor_pointer()
                                                .bg(if active { p.accent_soft } else { p.layer })
                                                .text_size(px(11.))
                                                .text_color(if active { p.accent } else { p.ink_2 })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.vault_tag_filter = None;
                                                    cx.notify();
                                                }))
                                                .child("全部标签")
                                        })
                                        .children(
                                            all_tags.into_iter().enumerate().map(|(i, tag)| {
                                                let active = self.vault_tag_filter.as_deref()
                                                    == Some(tag.as_str());
                                                let tc = tag.clone();
                                                div()
                                                    .id(("vtag-item", i))
                                                    .px_2()
                                                    .py(px(2.))
                                                    .rounded(px(5.))
                                                    .cursor_pointer()
                                                    .bg(if active {
                                                        p.accent_soft
                                                    } else {
                                                        p.layer
                                                    })
                                                    .text_size(px(11.))
                                                    .text_color(if active {
                                                        p.accent
                                                    } else {
                                                        p.ink_2
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.vault_tag_filter = Some(tc.clone());
                                                        cx.notify();
                                                    }))
                                                    .child(format!("#{tag}"))
                                            }),
                                        )
                                    }),
                            )
                            .child(div().w(px(280.)).child(Input::new(&self.vault_search).xsmall())),
                    )
                    // Progress sweep while testing / batch pinging
                    .when(any_busy, |el| {
                        el.child(progress_sweep_bar("conn-test-sweep", p.accent))
                    })
                    // Main Content: Table OR Card Grid
                    .child(match self.vault_view_mode {
                        VaultViewMode::Table => {
                            self.render_vault_table(p, filtered, reduced, cx).into_any_element()
                        }
                        VaultViewMode::Cards => {
                            self.render_vault_cards(p, filtered, reduced, cx).into_any_element()
                        }
                    }),
            )
            // Right: Smoothly sliding Argus 348px Inspector Drawer
            .when(insp_w > 1.0, |el| {
                el.child(
                    div()
                        .w(px(insp_w))
                        .h_full()
                        .flex_shrink_0()
                        .overflow_hidden()
                        .opacity(insp_op)
                        .child(self.render_connection_inspector(p, reduced, cx)),
                )
            })
    }

    fn render_vault_table(
        &self,
        p: &ArgusPalette,
        filtered: Vec<ConnectionProfile>,
        reduced: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            // Dense Table Header
            .child(
                div()
                    .w_full()
                    .px_4()
                    .py_2()
                    .bg(p.surface_subtle)
                    .border_b_1()
                    .border_color(p.border)
                    .flex()
                    .items_center()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.ink_2)
                    .child(div().w(px(28.)).flex_shrink_0())
                    .child(div().w(px(176.)).flex_shrink_0().pr_3().child("别名 / 名称"))
                    .child(div().w(px(86.)).flex_shrink_0().pr_2().child("类型"))
                    .child(div().flex_1().min_w_0().pr_3().child("目标地址 / 隧道"))
                    .child(div().w(px(94.)).flex_shrink_0().pr_2().child("凭据"))
                    .child(div().w(px(72.)).flex_shrink_0().pr_2().child("环境"))
                    .child(div().w(px(96.)).flex_shrink_0().pr_2().child("MCP 策略"))
                    .child(div().w(px(62.)).flex_shrink_0().text_right().pr_2().child("延迟"))
                    .child(div().w(px(120.)).flex_shrink_0().text_right().child("快捷操作")),
            )
            // Table Rows
            .child(
                div()
                    .flex_1()
                    .overflow_y_scrollbar()
                    .children(if filtered.is_empty() {
                        vec![
                            div()
                                .p_8()
                                .text_center()
                                .text_color(p.ink_3)
                                .child("当前筛选下没有连接。可点击右上角「导入配置」导入 ~/.ssh/config、~/.ai-ssh、~/.server-use，或「+ 新建连接」。")
                                .into_any_element(),
                        ]
                    } else {
                        filtered
                            .into_iter()
                            .enumerate()
                            .map(|(idx, c)| {
                                let selected = self.selected_conn_id.as_deref() == Some(&c.id);
                                let cid = c.id.clone();
                                let cid_fav = c.id.clone();
                                let cid_ctx = c.id.clone();
                                let c_dbl = c.clone();
                                let c_open = c.clone();
                                let c_del = c.clone();
                                let has_open_tab = self.has_active_session_for(&c.alias);

                                let latency_str = match c.last_latency_ms {
                                    Some(ms) => format!("{ms} ms"),
                                    None => "—".into(),
                                };
                                let via = c
                                    .jump_host_alias
                                    .as_ref()
                                    .map(|j| format!("  via {j}"))
                                    .unwrap_or_default();
                                let (auth_lbl, auth_col) = auth_badge_info(p, &c);

                                div()
                                    .id(("conn-row", idx))
                                    .w_full()
                                    .px_4()
                                    .py_2()
                                    .border_b_1()
                                    .border_color(p.border)
                                    .bg(if selected {
                                        p.accent_soft
                                    } else {
                                        hsla(0., 0., 0., 0.)
                                    })
                                    .hover(|s| s.bg(if selected { p.accent_soft } else { p.hover }))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                            this.select_connection(cid.clone(), cx);
                                            if ev.click_count >= 2 {
                                                this.open_connection_primary(&c_dbl, window, cx);
                                            }
                                        }),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                            this.select_connection(cid_ctx.clone(), cx);
                                            this.open_context_menu(
                                                ev.position,
                                                ContextMenuTarget::Connection(cid_ctx.clone()),
                                                cx,
                                            );
                                        }),
                                    )
                                    // Favorite star toggle
                                    .child(
                                        div()
                                            .id(("conn-star", idx))
                                            .w(px(28.))
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toggle_favorite_conn(&cid_fav, cx);
                                                }),
                                            )
                                            .child(
                                                Icon::new(if c.favorite {
                                                    IconName::StarFill
                                                } else {
                                                    IconName::Star
                                                })
                                                .size(px(13.))
                                                .text_color(if c.favorite { p.warn } else { p.ink_3 }),
                                            ),
                                    )
                                    // Alias / Name + live session dot
                                    .child(
                                        div()
                                            .w(px(176.))
                                            .flex_shrink_0()
                                            .pr_3()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .when(has_open_tab, |el| {
                                                        el.child(breathing_dot(
                                                            ("row-live-dot", idx),
                                                            p.success,
                                                            !reduced,
                                                        ))
                                                    })
                                                    .child(
                                                        div()
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .truncate()
                                                            .child(c.alias.clone()),
                                                    ),
                                            )
                                            .when(c.name != c.alias, |el| {
                                                el.child(
                                                    div()
                                                        .text_size(px(11.))
                                                        .text_color(p.ink_3)
                                                        .truncate()
                                                        .child(c.name.clone()),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .w(px(86.))
                                            .flex_shrink_0()
                                            .pr_2()
                                            .flex()
                                            .items_center()
                                            .child(pill_badge(
                                                p,
                                                c.kind.display_name(),
                                                p.kind_color(c.kind),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .pr_3()
                                            .font_family("Cascadia Mono")
                                            .text_size(px(12.))
                                            .text_color(p.ink_2)
                                            .truncate()
                                            .child(format!("{}{}", c.endpoint_display(), via)),
                                    )
                                    .child(
                                        div()
                                            .w(px(94.))
                                            .flex_shrink_0()
                                            .pr_2()
                                            .flex()
                                            .items_center()
                                            .child(pill_badge(p, auth_lbl, auth_col)),
                                    )
                                    .child(
                                        div()
                                            .w(px(72.))
                                            .flex_shrink_0()
                                            .pr_2()
                                            .flex()
                                            .items_center()
                                            .child(pill_badge(
                                                p,
                                                c.env.label(),
                                                p.env_color(c.env),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .w(px(96.))
                                            .flex_shrink_0()
                                            .pr_2()
                                            .flex()
                                            .items_center()
                                            .child(pill_badge(
                                                p,
                                                c.mcp_policy.label_zh(),
                                                p.policy_color(c.mcp_policy),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .w(px(62.))
                                            .flex_shrink_0()
                                            .pr_2()
                                            .text_right()
                                            .font_family("Cascadia Mono")
                                            .text_size(px(12.))
                                            .text_color(if c.last_latency_ms.is_some() {
                                                p.success
                                            } else {
                                                p.ink_3
                                            })
                                            .child(latency_str),
                                    )
                                    .child(
                                        div()
                                            .w(px(120.))
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .justify_end()
                                            .gap_1p5()
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .child(
                                                Button::new(("conn-row-open", idx))
                                                    .primary()
                                                    .xsmall()
                                                    .label(if c.kind.is_database() {
                                                        "打开库"
                                                    } else {
                                                        "终端"
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.open_connection_primary(
                                                                &c_open, window, cx,
                                                            );
                                                        },
                                                    )),
                                            )
                                            .child(
                                                Button::new(("conn-row-del", idx))
                                                    .xsmall()
                                                    .label("删除")
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.request_delete_connection(
                                                            c_del.clone(),
                                                            cx,
                                                        );
                                                    })),
                                            ),
                                    )
                                    .into_any_element()
                            })
                            .collect()
                    }),
            )
    }

    /// Termius-style unified Asset Cards Grid for both SSH and Database connections
    fn render_vault_cards(
        &self,
        p: &ArgusPalette,
        filtered: Vec<ConnectionProfile>,
        reduced: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex_1()
            .min_h_0()
            .p_4()
            .overflow_y_scrollbar()
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .children(if filtered.is_empty() {
                        vec![
                            section_card(p)
                                .w_full()
                                .p_8()
                                .text_center()
                                .text_color(p.ink_3)
                                .child("没有匹配的资产。点击右上角「导入配置」或「+ 新建连接」。")
                                .into_any_element(),
                        ]
                    } else {
                        filtered
                            .into_iter()
                            .enumerate()
                            .map(|(i, c)| {
                                let selected = self.selected_conn_id.as_deref() == Some(&c.id);
                                let cid = c.id.clone();
                                let cid_fav = c.id.clone();
                                let cid_ctx = c.id.clone();
                                let c_dbl = c.clone();
                                let c_open = c.clone();
                                let c_wt = c.clone();
                                let c_test = c.clone();
                                let c_edit = c.clone();
                                let c_del = c.clone();
                                let al_sftp = c.alias.clone();
                                let is_testing = self.testing_conn_id.as_deref() == Some(&c.id);
                                let open_term_id = self
                                    .ssh_term_tabs
                                    .iter()
                                    .find(|t| t.alias == c.alias && t.session.is_some())
                                    .map(|t| t.id);
                                let open_db_id = self
                                    .db_tabs
                                    .iter()
                                    .find(|t| t.alias == c.alias)
                                    .map(|t| t.id);
                                let is_live = open_term_id.is_some() || open_db_id.is_some();
                                let (auth_lbl, auth_col) = auth_badge_info(p, &c);

                                section_card(p)
                                    .id(("vault-card", i))
                                    .w(px(332.))
                                    .p_3p5()
                                    .border_color(if selected {
                                        Hsla::from(p.accent)
                                    } else {
                                        p.border
                                    })
                                    .hover(|s| s.border_color(p.border_strong))
                                    .cursor_pointer()
                                    .flex()
                                    .flex_col()
                                    .gap_2p5()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                            this.select_connection(cid.clone(), cx);
                                            if ev.click_count >= 2 {
                                                this.open_connection_primary(&c_dbl, window, cx);
                                            }
                                        }),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Right,
                                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                            this.select_connection(cid_ctx.clone(), cx);
                                            this.open_context_menu(
                                                ev.position,
                                                ContextMenuTarget::Connection(cid_ctx.clone()),
                                                cx,
                                            );
                                        }),
                                    )
                                    // Row 1: Star + Live dot + Alias + Kind/Env badges
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .min_w_0()
                                                    .child(
                                                        div()
                                                            .id(("vcard-star", i))
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        cx.stop_propagation();
                                                                        this.toggle_favorite_conn(
                                                                            &cid_fav, cx,
                                                                        );
                                                                    },
                                                                ),
                                                            )
                                                            .child(
                                                                Icon::new(if c.favorite {
                                                                    IconName::StarFill
                                                                } else {
                                                                    IconName::Star
                                                                })
                                                                .size(px(13.))
                                                                .text_color(if c.favorite {
                                                                    p.warn
                                                                } else {
                                                                    p.ink_3
                                                                }),
                                                            ),
                                                    )
                                                    .when(is_live, |el| {
                                                        el.child(breathing_dot(
                                                            ("vcard-dot", i),
                                                            p.success,
                                                            !reduced,
                                                        ))
                                                    })
                                                    .child(
                                                        div()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_size(px(14.))
                                                            .truncate()
                                                            .child(c.alias.clone()),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .child(pill_badge(
                                                        p,
                                                        c.kind.display_name(),
                                                        p.kind_color(c.kind),
                                                    ))
                                                    .child(pill_badge(
                                                        p,
                                                        c.env.label(),
                                                        p.env_color(c.env),
                                                    )),
                                            ),
                                    )
                                    // Row 2: user@endpoint
                                    .child(
                                        div()
                                            .font_family("Cascadia Mono")
                                            .text_size(px(12.))
                                            .text_color(p.ink_2)
                                            .truncate()
                                            .child(if c.username.is_empty() {
                                                c.endpoint_display()
                                            } else {
                                                format!("{}@{}", c.username, c.endpoint_display())
                                            }),
                                    )
                                    // Row 3: Auth + Latency + MCP Policy + Jump
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap_1p5()
                                            .child(pill_badge(p, auth_lbl, auth_col))
                                            .child(pill_badge(
                                                p,
                                                c.mcp_policy.label_zh(),
                                                p.policy_color(c.mcp_policy),
                                            ))
                                            .when_some(c.last_latency_ms, |el, ms| {
                                                el.child(pill_badge(
                                                    p,
                                                    format!("{ms} ms"),
                                                    p.success,
                                                ))
                                            })
                                            .when_some(c.jump_host_alias.clone(), |el, j| {
                                                el.child(pill_badge(
                                                    p,
                                                    format!("via {j}"),
                                                    p.purple,
                                                ))
                                            }),
                                    )
                                    // Row 4: Action Bar
                                    .child(
                                        div()
                                            .pt_2()
                                            .border_t_1()
                                            .border_color(p.border)
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_1p5()
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1p5()
                                                    .child(
                                                        Button::new(("vcard-open", i))
                                                            .primary()
                                                            .xsmall()
                                                            .label(if c.kind.is_database() {
                                                                if open_db_id.is_some() {
                                                                    "切到库"
                                                                } else {
                                                                    "打开库"
                                                                }
                                                            } else if open_term_id.is_some() {
                                                                "切到终端"
                                                            } else {
                                                                "打开终端"
                                                            })
                                                            .on_click(cx.listener(
                                                                move |this, _, window, cx| {
                                                                    if let Some(tid) = open_term_id {
                                                                        this.switch_global_tab(
                                                                            GlobalTab::Terminal(tid),
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    } else {
                                                                        this.open_connection_primary(
                                                                            &c_open, window, cx,
                                                                        );
                                                                    }
                                                                },
                                                            )),
                                                    )
                                                    .when(c.kind == ConnectionKind::Ssh, |el| {
                                                        el.child(
                                                            Button::new(("vcard-sftp", i))
                                                                .xsmall()
                                                                .label("SFTP")
                                                                .on_click(cx.listener(
                                                                    move |this, _, window, cx| {
                                                                        this.ssh_open_sftp_tab(
                                                                            al_sftp.clone(),
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    },
                                                                )),
                                                        )
                                                        .child(
                                                            Button::new(("vcard-wt", i))
                                                                .xsmall()
                                                                .icon(IconName::ExternalLink)
                                                                .label("WT")
                                                                .on_click(cx.listener(
                                                                    move |this, _, _, cx| {
                                                                        this.launch_external_terminal(
                                                                            &c_wt, cx,
                                                                        );
                                                                    },
                                                                )),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_1()
                                                    .child(
                                                        Button::new(("vcard-test", i))
                                                            .xsmall()
                                                            .label(if is_testing {
                                                                "..."
                                                            } else {
                                                                "测活"
                                                            })
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.test_connection_async(
                                                                        c_test.clone(),
                                                                        cx,
                                                                    );
                                                                },
                                                            )),
                                                    )
                                                    .child(
                                                        Button::new(("vcard-edit", i))
                                                            .xsmall()
                                                            .label("编辑")
                                                            .on_click(cx.listener(
                                                                move |this, _, window, cx| {
                                                                    this.open_edit_connection_form(
                                                                        &c_edit, window, cx,
                                                                    );
                                                                },
                                                            )),
                                                    )
                                                    .child(
                                                        Button::new(("vcard-del", i))
                                                            .danger()
                                                            .xsmall()
                                                            .label("删")
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.request_delete_connection(
                                                                        c_del.clone(),
                                                                        cx,
                                                                    );
                                                                },
                                                            )),
                                                    ),
                                            ),
                                    )
                                    .into_any_element()
                            })
                            .collect()
                    }),
            )
    }

    fn has_active_session_for(&self, alias: &str) -> bool {
        self.ssh_term_tabs
            .iter()
            .any(|t| t.alias == alias && t.session.is_some())
            || self.db_tabs.iter().any(|t| t.alias == alias)
            || self.ssh_sftp_tabs.iter().any(|t| t.alias == alias)
    }

    fn render_connection_inspector(
        &self,
        p: &ArgusPalette,
        reduced: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(conn) = self.selected_connection().cloned() else {
            return div()
                .w(px(348.))
                .h_full()
                .flex_shrink_0()
                .bg(p.surface_subtle)
                .border_l_1()
                .border_color(p.border)
                .p_5()
                .flex()
                .items_center()
                .justify_center()
                .text_color(p.ink_3)
                .child("选择左侧连接以查看详情与安全策略（双击快速连接，右键更多操作）")
                .into_any_element();
        };

        let is_testing = self.testing_conn_id.as_deref() == Some(&conn.id);
        let c_for_test = conn.clone();
        let c_for_edit = conn.clone();
        let c_for_open = conn.clone();
        let c_for_wt = conn.clone();
        let c_for_del = conn.clone();
        let id_fav = conn.id.clone();
        let al_sftp = conn.alias.clone();
        let (auth_lbl, auth_col) = auth_badge_info(p, &conn);

        let policies = [
            McpPolicy::Disabled,
            McpPolicy::ReadOnly,
            McpPolicy::ConfirmWrites,
            McpPolicy::ConfirmHighRisk,
        ];

        let drawer = div()
            .w(px(348.))
            .h_full()
            .flex_shrink_0()
            .bg(p.surface_subtle)
            .border_l_1()
            .border_color(p.border)
            .p_4()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_4()
            // Header
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .id("insp-fav-toggle")
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.toggle_favorite_conn(&id_fav, cx);
                                            }))
                                            .child(
                                                Icon::new(if conn.favorite {
                                                    IconName::StarFill
                                                } else {
                                                    IconName::Star
                                                })
                                                .size(px(15.))
                                                .text_color(if conn.favorite {
                                                    p.warn
                                                } else {
                                                    p.ink_3
                                                }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(16.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .truncate()
                                            .child(conn.alias.clone()),
                                    ),
                            )
                            .child(pill_badge(p, conn.env.label(), p.env_color(conn.env))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(pill_badge(
                                p,
                                conn.kind.display_name(),
                                p.kind_color(conn.kind),
                            ))
                            .child(pill_badge(p, auth_lbl, auth_col)),
                    ),
            )
            // Quick Action Buttons
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        Button::new("insp-open-ws")
                            .primary()
                            .small()
                            .label(if conn.kind.is_database() {
                                "打开数据库标签"
                            } else {
                                "打开 SSH 终端"
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_connection_primary(&c_for_open, window, cx);
                            })),
                    )
                    .child(
                        Button::new("insp-test-conn")
                            .small()
                            .icon(IconName::RefreshCw)
                            .label(if is_testing { "测活中..." } else { "测试连通" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.test_connection_async(c_for_test.clone(), cx);
                            })),
                    )
                    .when(conn.kind == ConnectionKind::Ssh, |el| {
                        el.child(
                            Button::new("insp-open-sftp")
                                .small()
                                .icon(IconName::FolderOpen)
                                .label("SFTP")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.ssh_open_sftp_tab(al_sftp.clone(), window, cx);
                                })),
                        )
                        .child(
                            Button::new("insp-open-wt")
                                .small()
                                .icon(IconName::ExternalLink)
                                .label("WT")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.launch_external_terminal(&c_for_wt, cx);
                                })),
                        )
                    }),
            )
            // Connection Metadata Card
            .child(
                section_card(p)
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(meta_row(p, "目标地址", conn.endpoint_display()))
                    .child(meta_row(
                        p,
                        "用户名",
                        if conn.username.is_empty() {
                            "—".into()
                        } else {
                            conn.username.clone()
                        },
                    ))
                    .when_some(conn.database.clone(), |el, db| {
                        el.child(meta_row(p, "默认库 / 路径", db))
                    })
                    .when_some(conn.jump_host_alias.clone(), |el, j| {
                        el.child(meta_row(p, "跳板 / 隧道", format!("经由 SSH: {j}")))
                    })
                    .when(conn.kind == ConnectionKind::Ssh, |el| {
                        el.child(meta_row(p, "执行模式", conn.ssh_exec_mode.as_str().into()))
                            .when_some(conn.ssh_key_path.clone(), |el, kp| {
                                el.child(meta_row(p, "私钥路径", kp))
                            })
                    })
                    .child(meta_row(
                        p,
                        "TLS 加密",
                        if conn.use_tls { "开启".into() } else { "关闭".into() },
                    )),
            )
            // MCP Security Policy Switcher
            .child(
                section_card(p)
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(12.))
                            .child("AI (MCP) 权限策略"),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1p5()
                            .children(policies.iter().enumerate().map(|(i, pol)| {
                                let active = conn.mcp_policy == *pol;
                                let pol_c = *pol;
                                div()
                                    .id(("insp-pol", i))
                                    .px_2()
                                    .py_1()
                                    .rounded(px(5.))
                                    .cursor_pointer()
                                    .bg(if active { p.accent_soft } else { p.layer })
                                    .border_1()
                                    .border_color(if active {
                                        Hsla::from(p.accent)
                                    } else {
                                        p.border
                                    })
                                    .text_size(px(11.))
                                    .text_color(if active { p.accent } else { p.ink_2 })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.update_selected_policy(pol_c, cx);
                                    }))
                                    .child(pol.label_zh())
                            })),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.ink_3)
                            .child("AI 仅通过别名调用，凭据永远不会暴露到 MCP 参数或返回中。"),
                    ),
            )
            .when(!conn.notes.trim().is_empty(), |el| {
                el.child(
                    section_card(p)
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_size(px(11.)).text_color(p.ink_3).child("备注"))
                        .child(div().text_size(px(12.)).child(conn.notes.clone())),
                )
            })
            // Edit / Delete footer
            .child(
                div()
                    .pt_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        Button::new("insp-edit-btn")
                            .small()
                            .label("编辑配置")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_edit_connection_form(&c_for_edit, window, cx);
                            })),
                    )
                    .child(
                        Button::new("insp-del-btn")
                            .danger()
                            .small()
                            .label("删除连接")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.request_delete_connection(c_for_del.clone(), cx);
                            })),
                    ),
            );

        if reduced {
            drawer.into_any_element()
        } else {
            drawer
                .with_animation(
                    ElementId::NamedInteger("insp-body-in".into(), self.inspector_seq),
                    Animation::new(Duration::from_millis(180)).with_easing(ease_enter),
                    |el, d| el.opacity(0.35 + 0.65 * d).mt(px(6.0 * (1.0 - d))),
                )
                .into_any_element()
        }
    }

    pub fn render_connection_form_modal(
        &self,
        p: &ArgusPalette,
        reduced: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let kinds = [
            ConnectionKind::Ssh,
            ConnectionKind::MySql,
            ConnectionKind::Postgres,
            ConnectionKind::Sqlite,
            ConnectionKind::Redis,
        ];
        let envs = [EnvTag::Prod, EnvTag::Staging, EnvTag::Dev, EnvTag::Local];
        let policies = [
            McpPolicy::ReadOnly,
            McpPolicy::ConfirmWrites,
            McpPolicy::ConfirmHighRisk,
            McpPolicy::Disabled,
        ];

        let card = section_card(p)
            .w(px(640.))
            .max_h(px(740.))
            .p_5()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if self.form.editing_id.is_some() {
                                "编辑凭据与连接"
                            } else {
                                "新建凭据与连接"
                            }),
                    )
                    .child(
                        Button::new("modal-close-x")
                            .ghost()
                            .xsmall()
                            .label("✕")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.form.open = false;
                                cx.notify();
                            })),
                    ),
            )
            // Kind selector
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(80.)).text_size(px(12.)).text_color(p.ink_2).child("连接类型"))
                    .children(kinds.iter().enumerate().map(|(i, k)| {
                        let active = self.form.kind == *k;
                        let kv = *k;
                        div()
                            .id(("form-kind", i))
                            .px_2p5()
                            .py_1()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .bg(if active { p.accent_soft } else { p.layer })
                            .border_1()
                            .border_color(if active { Hsla::from(p.accent) } else { p.border })
                            .text_size(px(12.))
                            .text_color(if active { p.accent } else { p.ink_2 })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.form.kind = kv;
                                let dp = kv.default_port();
                                this.form.port.update(cx, |s, cx| {
                                    s.set_value(
                                        if dp > 0 { dp.to_string() } else { String::new() },
                                        window,
                                        cx,
                                    )
                                });
                                cx.notify();
                            }))
                            .child(k.display_name())
                    })),
            )
            // Env & MCP Policy
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(80.)).text_size(px(12.)).text_color(p.ink_2).child("环境标签"))
                    .children(envs.iter().enumerate().map(|(i, e)| {
                        let active = self.form.env == *e;
                        let ev = *e;
                        div()
                            .id(("form-env", i))
                            .px_2()
                            .py_1()
                            .rounded(px(5.))
                            .cursor_pointer()
                            .bg(if active { p.accent_soft } else { p.layer })
                            .border_1()
                            .border_color(if active { Hsla::from(p.accent) } else { p.border })
                            .text_size(px(11.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.form.env = ev;
                                cx.notify();
                            }))
                            .child(e.label())
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(80.)).text_size(px(12.)).text_color(p.ink_2).child("MCP 策略"))
                    .children(policies.iter().enumerate().map(|(i, pol)| {
                        let active = self.form.mcp_policy == *pol;
                        let pv = *pol;
                        div()
                            .id(("form-pol", i))
                            .px_2()
                            .py_1()
                            .rounded(px(5.))
                            .cursor_pointer()
                            .bg(if active { p.accent_soft } else { p.layer })
                            .border_1()
                            .border_color(if active { Hsla::from(p.accent) } else { p.border })
                            .text_size(px(11.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.form.mcp_policy = pv;
                                cx.notify();
                            }))
                            .child(pol.label_zh())
                    })),
            )
            .child(form_field_row(p, "连接别名 *", Input::new(&self.form.alias).small()))
            .child(form_field_row(p, "显示名称", Input::new(&self.form.name).small()))
            .when(self.form.kind != ConnectionKind::Sqlite, |el| {
                el.child(
                    div()
                        .flex()
                        .gap_3()
                        .child(div().flex_1().child(form_field_row(
                            p,
                            "主机地址",
                            Input::new(&self.form.host).small(),
                        )))
                        .child(div().w(px(180.)).child(form_field_row(
                            p,
                            "端口",
                            Input::new(&self.form.port).small(),
                        ))),
                )
            })
            .when(self.form.kind != ConnectionKind::Sqlite, |el| {
                el.child(form_field_row(p, "用户名", Input::new(&self.form.username).small()))
                    .child(form_field_row(p, "密码 (DPAPI)", Input::new(&self.form.password).small()))
            })
            .when(self.form.kind.is_database(), |el| {
                el.child(form_field_row(
                    p,
                    if self.form.kind == ConnectionKind::Sqlite {
                        "SQLite 文件"
                    } else if self.form.kind == ConnectionKind::Redis {
                        "Redis DB"
                    } else {
                        "默认数据库"
                    },
                    Input::new(&self.form.database).small(),
                ))
            })
            .when(self.form.kind == ConnectionKind::Ssh, |el| {
                let auths = [
                    (SshAuthKind::Password, "密码 / 交互认证"),
                    (SshAuthKind::PrivateKeyFile, "私钥文件"),
                ];
                let execs = [
                    (SshExecMode::Auto, "Auto (优先Exec)"),
                    (SshExecMode::Exec, "仅 Exec"),
                    (SshExecMode::PtyShell, "PTY 堡垒机模式"),
                ];
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().w(px(80.)).text_size(px(12.)).text_color(p.ink_2).child("认证方式"))
                        .children(auths.iter().enumerate().map(|(i, (a, lbl))| {
                            let active = self.form.ssh_auth_kind == *a;
                            let av = *a;
                            div()
                                .id(("form-auth", i))
                                .px_2()
                                .py_1()
                                .rounded(px(5.))
                                .cursor_pointer()
                                .bg(if active { p.accent_soft } else { p.layer })
                                .border_1()
                                .border_color(if active { Hsla::from(p.accent) } else { p.border })
                                .text_size(px(11.))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.form.ssh_auth_kind = av;
                                    cx.notify();
                                }))
                                .child(*lbl)
                        })),
                )
                .when(self.form.ssh_auth_kind == SshAuthKind::PrivateKeyFile, |el| {
                    el.child(form_field_row(p, "私钥路径", Input::new(&self.form.key_path).small()))
                        .child(form_field_row(p, "私钥口令", Input::new(&self.form.passphrase).small()))
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().w(px(80.)).text_size(px(12.)).text_color(p.ink_2).child("命令模式"))
                        .children(execs.iter().enumerate().map(|(i, (m, lbl))| {
                            let active = self.form.ssh_exec_mode == *m;
                            let mv = *m;
                            div()
                                .id(("form-exec", i))
                                .px_2()
                                .py_1()
                                .rounded(px(5.))
                                .cursor_pointer()
                                .bg(if active { p.accent_soft } else { p.layer })
                                .border_1()
                                .border_color(if active { Hsla::from(p.accent) } else { p.border })
                                .text_size(px(11.))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.form.ssh_exec_mode = mv;
                                    cx.notify();
                                }))
                                .child(*lbl)
                        })),
                )
            })
            .when(self.form.kind != ConnectionKind::Sqlite, |el| {
                el.child(form_field_row(
                    p,
                    "SSH 隧道/跳板",
                    Input::new(&self.form.jump_host).small(),
                ))
            })
            .child(form_field_row(p, "标签", Input::new(&self.form.tags).small()))
            .child(form_field_row(p, "备注", Input::new(&self.form.notes).small()))
            .when(self.form.kind.is_database() && self.form.kind != ConnectionKind::Sqlite, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Button::new("form-tls-toggle")
                                .ghost()
                                .xsmall()
                                .label(if self.form.use_tls {
                                    "☑ 启用 TLS 加密连接"
                                } else {
                                    "☐ 启用 TLS 加密连接"
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.form.use_tls = !this.form.use_tls;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(p.border)
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("form-cancel-btn")
                            .small()
                            .label("取消")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.form.open = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("form-save-btn")
                            .primary()
                            .small()
                            .label("安全保存 (DPAPI)")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_connection_form(cx);
                            })),
                    ),
            );

        let animated_card = if reduced {
            card.into_any_element()
        } else {
            card.with_animation(
                ElementId::NamedInteger("conn-modal-card".into(), self.form_seq),
                Animation::new(Duration::from_millis(220)).with_easing(ease_out),
                |el, d| el.opacity(d).mt(px(16.0 * (1.0 - d))),
            )
            .into_any_element()
        };

        let scrim = div()
            .id("conn-modal-scrim")
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.52))
            .flex()
            .items_center()
            .justify_center()
            .child(animated_card);

        if reduced {
            scrim.into_any_element()
        } else {
            scrim
                .with_animation(
                    ElementId::NamedInteger("conn-modal-scrim-a".into(), self.form_seq),
                    Animation::new(Duration::from_millis(180)).with_easing(ease_out),
                    |el, d| el.opacity(d),
                )
                .into_any_element()
        }
    }

    pub fn render_import_modal(
        &self,
        p: &ArgusPalette,
        reduced: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let card = section_card(p)
            .w(px(620.))
            .max_h(px(640.))
            .p_5()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!(
                                "导入本机 SSH 配置（扫描到 {} 条）",
                                self.import_candidates.len()
                            )),
                    )
                    .child(
                        Button::new("imp-close-x")
                            .ghost()
                            .xsmall()
                            .label("✕")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.import_modal_open = false;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.ink_2)
                    .child("只读扫描 ~/.ssh/config、~/.ai-ssh/hosts.json、~/.server-use/servers.yaml，不修改原文件；导入后默认策略为「仅只读」。"),
            )
            .child(
                div()
                    .flex_1()
                    .max_h(px(380.))
                    .overflow_y_scrollbar()
                    .border_1()
                    .border_color(p.border)
                    .rounded(px(6.))
                    .children(if self.import_candidates.is_empty() {
                        vec![
                            div()
                                .p_6()
                                .text_center()
                                .text_color(p.ink_3)
                                .child("未在本机检测到可导入的 SSH 配置条目。")
                                .into_any_element(),
                        ]
                    } else {
                        self.import_candidates
                            .iter()
                            .enumerate()
                            .map(|(i, c)| {
                                let checked = self.import_selected.contains(&i);
                                div()
                                    .id(("imp-row", i))
                                    .px_3()
                                    .py_2()
                                    .border_b_1()
                                    .border_color(p.border)
                                    .hover(|s| s.bg(p.hover))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.import_selected.contains(&i) {
                                            this.import_selected.remove(&i);
                                        } else {
                                            this.import_selected.insert(i);
                                        }
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                Icon::new(if checked {
                                                    IconName::CircleCheck
                                                } else {
                                                    IconName::Square
                                                })
                                                .size(px(14.))
                                                .text_color(if checked { p.accent } else { p.ink_3 }),
                                            )
                                            .child(
                                                div()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(c.alias.clone()),
                                            )
                                            .child(
                                                div()
                                                    .font_family("Cascadia Mono")
                                                    .text_size(px(11.))
                                                    .text_color(p.ink_2)
                                                    .child(format!(
                                                        "{}@{}:{}",
                                                        c.username, c.host, c.port
                                                    )),
                                            ),
                                    )
                                    .child(pill_badge(p, c.source.label(), p.ink_2))
                                    .into_any_element()
                            })
                            .collect()
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("imp-cancel")
                            .small()
                            .label("取消")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.import_modal_open = false;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("imp-confirm")
                            .primary()
                            .small()
                            .label(format!("导入已选 ({})", self.import_selected.len()))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.execute_import_selected(cx);
                            })),
                    ),
            );

        let animated_card = if reduced {
            card.into_any_element()
        } else {
            card.with_animation(
                ElementId::NamedInteger("imp-modal-card".into(), self.import_seq),
                Animation::new(Duration::from_millis(220)).with_easing(ease_out),
                |el, d| el.opacity(d).mt(px(16.0 * (1.0 - d))),
            )
            .into_any_element()
        };

        let scrim = div()
            .id("import-modal-scrim")
            .absolute()
            .inset_0()
            .bg(hsla(0., 0., 0., 0.52))
            .flex()
            .items_center()
            .justify_center()
            .child(animated_card);

        if reduced {
            scrim.into_any_element()
        } else {
            scrim
                .with_animation(
                    ElementId::NamedInteger("imp-modal-scrim-a".into(), self.import_seq),
                    Animation::new(Duration::from_millis(180)).with_easing(ease_out),
                    |el, d| el.opacity(d),
                )
                .into_any_element()
        }
    }
}

fn auth_badge_info(p: &ArgusPalette, c: &ConnectionProfile) -> (&'static str, Rgba) {
    if c.kind == ConnectionKind::Sqlite {
        return ("本地文件", p.purple);
    }
    if c.kind == ConnectionKind::Ssh {
        return match c.ssh_auth_kind {
            SshAuthKind::Password if c.has_password => ("🔒 密码已存", p.success),
            SshAuthKind::Password => ("⚠ 待补密码", p.warn),
            SshAuthKind::PrivateKeyFile => ("🔑 本地私钥", p.cyan),
            SshAuthKind::PrivateKeyInline => ("🔑 内置私钥", p.cyan),
        };
    }
    if c.has_password {
        ("🔒 密码已存", p.success)
    } else {
        ("无密码", p.ink_3)
    }
}

fn meta_row(p: &ArgusPalette, label: &'static str, value: String) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(div().text_size(px(11.)).text_color(p.ink_3).child(label))
        .child(
            div()
                .font_family("Cascadia Mono")
                .text_size(px(12.))
                .text_color(p.ink)
                .truncate()
                .child(value),
        )
}

fn form_field_row(
    p: &ArgusPalette,
    label: &'static str,
    input: impl IntoElement,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .w(px(90.))
                .flex_shrink_0()
                .text_size(px(12.))
                .text_color(p.ink_2)
                .child(label),
        )
        .child(div().flex_1().child(input))
}
