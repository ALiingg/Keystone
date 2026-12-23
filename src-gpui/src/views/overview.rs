use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use keystone_vault::ConnectionKind;

use crate::app::{KeystoneApp, NavTab};
use crate::motion::ease_out;
use crate::theme::ArgusPalette;
use crate::views::{pill_badge, section_card};

impl KeystoneApp {
    pub fn render_overview(&self, p: &ArgusPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let total = self.connections.len();
        let db_cnt = self.connections.iter().filter(|c| c.kind.is_database()).count();
        let ssh_cnt = self
            .connections
            .iter()
            .filter(|c| c.kind == ConnectionKind::Ssh)
            .count();
        let active_sessions =
            self.ssh_term_tabs.len() + self.db_tabs.len() + self.ssh_sftp_tabs.len();
        let tunnel_cnt = self.active_tunnels.len();
        let pending_cnt = self.pending_approvals.len();
        let reduced = self.is_reduced_motion(cx);
        let seq = self.page_seq;

        div()
            .size_full()
            .p_5()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_5()
            // Page Header (Argus display title)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(24.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink)
                                    .child("总览"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(p.ink_2)
                                    .child("资产库状态、活跃会话与端口隧道、AI (MCP) 审批调用概览"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("ov-cmdk-btn")
                                    .small()
                                    .label("快速直达 (Ctrl+K)")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_command_palette(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("ov-import-btn")
                                    .small()
                                    .label("导入本机配置")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_import_modal(cx);
                                    })),
                            )
                            .child(
                                Button::new("ov-new-conn-btn")
                                    .primary()
                                    .small()
                                    .label("+ 新建连接")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_new_connection_form(ConnectionKind::Ssh, window, cx);
                                    })),
                            ),
                    ),
            )
            // 4 Argus KPI Cards with staggered Fluent entrance
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .gap_3()
                    .child(kpi_card(
                        p,
                        0,
                        seq,
                        reduced,
                        "已存资产",
                        total.to_string(),
                        format!("SSH {ssh_cnt} · 数据库 {db_cnt}"),
                        p.accent,
                    ))
                    .child(kpi_card(
                        p,
                        1,
                        seq,
                        reduced,
                        "活跃会话 / 隧道",
                        format!("{active_sessions} / {tunnel_cnt}"),
                        format!(
                            "终端 {} · 数据库 {} · SFTP {}",
                            self.ssh_term_tabs.len(),
                            self.db_tabs.len(),
                            self.ssh_sftp_tabs.len()
                        ),
                        p.success,
                    ))
                    .child(kpi_card(
                        p,
                        2,
                        seq,
                        reduced,
                        "待审批 MCP",
                        pending_cnt.to_string(),
                        if pending_cnt > 0 {
                            "需要你手动确认".into()
                        } else {
                            "当前队列清空".into()
                        },
                        if pending_cnt > 0 { p.warn } else { p.ink_2 },
                    ))
                    .child(kpi_card(
                        p,
                        3,
                        seq,
                        reduced,
                        "审计记录",
                        self.audits.len().to_string(),
                        "DPAPI 加密 · 零明文泄露".into(),
                        p.purple,
                    )),
            )
            // Quick connections grid + recent MCP audits
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .gap_4()
                    // Left: Quick Connections (Favorites prioritized automatically)
                    .child(
                        section_card(p)
                            .flex_1()
                            .p_4()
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
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_size(px(14.))
                                            .child("快捷连接入口（收藏优先）"),
                                    )
                                    .child(
                                        Button::new("ov-all-conns")
                                            .ghost()
                                            .xsmall()
                                            .label("资产库 →")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.switch_tab(NavTab::Vaults, cx);
                                            })),
                                    ),
                            )
                            .children(if self.connections.is_empty() {
                                vec![
                                    div()
                                        .py_6()
                                        .text_center()
                                        .text_color(p.ink_3)
                                        .child("尚未添加连接。可点击右上角「导入本机配置」或「+ 新建连接」。")
                                        .into_any_element(),
                                ]
                            } else {
                                self.connections
                                    .iter()
                                    .take(8)
                                    .enumerate()
                                    .map(|(i, c)| {
                                        let id = c.id.clone();
                                        let c_open = c.clone();
                                        div()
                                            .id(("ov-conn", i))
                                            .px_3()
                                            .py_2()
                                            .rounded(px(6.))
                                            .bg(p.layer)
                                            .hover(|s| s.bg(p.hover_strong))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.select_connection(id.clone(), cx);
                                                this.open_connection_primary(&c_open, window, cx);
                                            }))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .min_w_0()
                                                    .when(c.favorite, |el| {
                                                        el.child(
                                                            Icon::new(IconName::StarFill)
                                                                .size(px(12.))
                                                                .text_color(p.warn),
                                                        )
                                                    })
                                                    .child(pill_badge(
                                                        p,
                                                        c.kind.display_name(),
                                                        p.kind_color(c.kind),
                                                    ))
                                                    .child(
                                                        div()
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .truncate()
                                                            .child(c.alias.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .font_family("Cascadia Mono")
                                                            .text_size(px(11.))
                                                            .text_color(p.ink_3)
                                                            .truncate()
                                                            .child(c.endpoint_display()),
                                                    ),
                                            )
                                            .child(pill_badge(
                                                p,
                                                c.mcp_policy.label_zh(),
                                                p.policy_color(c.mcp_policy),
                                            ))
                                            .into_any_element()
                                    })
                                    .collect()
                            }),
                    )
                    // Right: Recent Audits
                    .child(
                        section_card(p)
                            .flex_1()
                            .p_4()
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
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_size(px(14.))
                                            .child("最近 MCP 与本地审计"),
                                    )
                                    .child(
                                        Button::new("ov-all-audits")
                                            .ghost()
                                            .xsmall()
                                            .label("审计中心 →")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.switch_tab(NavTab::McpAudit, cx);
                                            })),
                                    ),
                            )
                            .children(if self.audits.is_empty() {
                                vec![
                                    div()
                                        .py_6()
                                        .text_center()
                                        .text_color(p.ink_3)
                                        .child("暂无执行与 MCP 审计记录。")
                                        .into_any_element(),
                                ]
                            } else {
                                self.audits
                                    .iter()
                                    .take(8)
                                    .map(|a| {
                                        let dec_color = match a.decision.as_str() {
                                            "Denied" | "Blocked" => p.danger,
                                            "ApprovedOnce" | "ApprovedSession" => p.warn,
                                            _ => p.success,
                                        };
                                        div()
                                            .px_3()
                                            .py_2()
                                            .rounded(px(6.))
                                            .bg(p.layer)
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap_2()
                                                            .child(
                                                                Icon::new(IconName::Bot)
                                                                    .size(px(12.))
                                                                    .text_color(p.accent),
                                                            )
                                                            .child(
                                                                div()
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_size(px(12.))
                                                                    .child(format!(
                                                                        "[{}] {}",
                                                                        a.alias, a.tool
                                                                    )),
                                                            ),
                                                    )
                                                    .child(pill_badge(
                                                        p,
                                                        a.decision.clone(),
                                                        dec_color,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .font_family("Cascadia Mono")
                                                    .text_size(px(11.))
                                                    .text_color(p.ink_2)
                                                    .truncate()
                                                    .child(a.action_summary.clone()),
                                            )
                                            .into_any_element()
                                    })
                                    .collect()
                            }),
                    ),
            )
    }
}

#[allow(clippy::too_many_arguments)]
fn kpi_card(
    p: &ArgusPalette,
    stagger_idx: usize,
    seq: u64,
    reduced: bool,
    title: &'static str,
    figure: String,
    subtitle: String,
    accent: Rgba,
) -> impl IntoElement {
    let card = section_card(p)
        .flex_1()
        .p_4()
        .flex()
        .flex_col()
        .gap_1p5()
        .child(div().text_size(px(12.)).text_color(p.ink_2).child(title))
        .child(
            div()
                .font_family("Cascadia Mono")
                .text_size(px(28.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(accent)
                .child(figure),
        )
        .child(div().text_size(px(11.)).text_color(p.ink_3).child(subtitle));

    if reduced {
        return card.into_any_element();
    }

    let delay_frac = (stagger_idx as f32) * 0.14;
    let total_ms = 240 + (stagger_idx as u64) * 55;
    card.with_animation(
        ElementId::NamedInteger(format!("kpi-{stagger_idx}").into(), seq),
        Animation::new(Duration::from_millis(total_ms)),
        move |el, raw| {
            let local = ((raw - delay_frac) / (1.0 - delay_frac).max(0.01)).clamp(0.0, 1.0);
            let t = ease_out(local);
            el.mt(px(10.0 * (1.0 - t))).opacity(0.18 + 0.82 * t)
        },
    )
    .into_any_element()
}
