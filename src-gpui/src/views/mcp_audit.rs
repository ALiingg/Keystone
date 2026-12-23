use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use keystone_ipc::ApprovalOutcome;
use keystone_policy::RiskLevel;

use crate::app::{KeystoneApp, McpSnippetTarget};
use crate::motion::{breathing_dot, ease_out};
use crate::theme::ArgusPalette;
use crate::views::{pill_badge, section_card};

impl KeystoneApp {
    pub fn render_mcp_audit(&self, p: &ArgusPalette, cx: &mut Context<Self>) -> impl IntoElement {
        let reduced = self.is_reduced_motion(cx);
        let targets = [
            (McpSnippetTarget::Antigravity, "Antigravity"),
            (McpSnippetTarget::DeepSeekHarness, "DeepSeek Harness"),
            (McpSnippetTarget::ClaudeCode, "Claude Code"),
            (McpSnippetTarget::Codex, "Codex"),
        ];
        let snippet = self.mcp_config_snippet(self.mcp_snippet_target);
        let snippet_copy = snippet.clone();

        div()
            .size_full()
            .p_5()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_5()
            // Title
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
                                    .child("MCP 安全审批与审计"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(p.ink_2)
                                    .child("管理 AI 客户端的实时写操作审批、查看不可篡改审计日志、一键复制四端 MCP 配置"),
                            ),
                    )
                    .child(
                        Button::new("audit-refresh-btn")
                            .small()
                            .icon(IconName::RefreshCw)
                            .label("刷新审计")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.reload_audits(cx);
                            })),
                    ),
            )
            // Pending Approval Queue
            .child(
                section_card(p)
                    .p_4()
                    .border_color(if self.pending_approvals.is_empty() {
                        p.border
                    } else {
                        Hsla::from(p.warn)
                    })
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::Bell)
                                    .size(px(15.))
                                    .text_color(if self.pending_approvals.is_empty() {
                                        p.ink_2
                                    } else {
                                        p.warn
                                    }),
                            )
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(14.))
                                    .child(format!(
                                        "实时 AI 审批队列 ({})",
                                        self.pending_approvals.len()
                                    )),
                            ),
                    )
                    .children(if self.pending_approvals.is_empty() {
                        vec![
                            div()
                                .py_3()
                                .text_size(px(12.))
                                .text_color(p.ink_3)
                                .child("当前没有待审批的 MCP 写操作或高危命令。当 AI 调用策略为「写入需审批 / 高危需审批」的连接时，请求会立即出现在此处。")
                                .into_any_element(),
                        ]
                    } else {
                        self.pending_approvals
                            .iter()
                            .enumerate()
                            .map(|(i, req)| {
                                let id_once = req.id.clone();
                                let id_sess = req.id.clone();
                                let id_deny = req.id.clone();
                                let is_high = req.risk == RiskLevel::HighRisk;
                                let risk_color = if is_high { p.danger } else { p.warn };
                                let card = div()
                                    .id(("appr-card", i))
                                    .p_3()
                                    .rounded(px(8.))
                                    .bg(if is_high { p.danger_soft } else { p.warn_soft })
                                    .border_1()
                                    .border_color(risk_color)
                                    .flex()
                                    .flex_col()
                                    .gap_2()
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
                                                    .child(breathing_dot(
                                                        ("appr-dot", i),
                                                        risk_color,
                                                        !reduced,
                                                    ))
                                                    .child(pill_badge(
                                                        p,
                                                        req.risk.label_zh(),
                                                        risk_color,
                                                    ))
                                                    .child(pill_badge(
                                                        p,
                                                        req.env.label(),
                                                        p.env_color(req.env),
                                                    ))
                                                    .child(
                                                        div()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .child(format!(
                                                                "{} → [{}] ({})",
                                                                req.tool, req.alias, req.endpoint
                                                            )),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(p.ink_2)
                                                    .child(req.reason.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .p_2p5()
                                            .rounded(px(6.))
                                            .bg(p.term_bg)
                                            .font_family("Cascadia Mono")
                                            .text_size(px(12.))
                                            .text_color(p.term_fg)
                                            .child(req.payload_preview.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_end()
                                            .gap_2()
                                            .child(
                                                Button::new(("appr-deny", i))
                                                    .danger()
                                                    .small()
                                                    .label("拒绝")
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.resolve_approval(
                                                            id_deny.clone(),
                                                            ApprovalOutcome::Denied {
                                                                reason: "用户在 Keystone GUI 拒绝了此次操作".into(),
                                                            },
                                                            cx,
                                                        );
                                                    })),
                                            )
                                            .when(!is_high, |el| {
                                                el.child(
                                                    Button::new(("appr-sess", i))
                                                        .small()
                                                        .label("批准此类 5 分钟")
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.resolve_approval(
                                                                id_sess.clone(),
                                                                ApprovalOutcome::ApprovedSession,
                                                                cx,
                                                            );
                                                        })),
                                                )
                                            })
                                            .child(
                                                Button::new(("appr-once", i))
                                                    .primary()
                                                    .small()
                                                    .label("仅批准本次")
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.resolve_approval(
                                                            id_once.clone(),
                                                            ApprovalOutcome::ApprovedOnce,
                                                            cx,
                                                        );
                                                    })),
                                            ),
                                    );
                                if reduced {
                                    card.into_any_element()
                                } else {
                                    card.with_animation(
                                        ("appr-card-in", i),
                                        Animation::new(Duration::from_millis(220))
                                            .with_easing(ease_out),
                                        |el, d| el.opacity(d).mt(px(8.0 * (1.0 - d))),
                                    )
                                    .into_any_element()
                                }
                            })
                            .collect()
                    }),
            )
            // One-click MCP Config Generator
            .child(
                section_card(p)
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
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_size(px(14.))
                                            .child("AI 客户端一键接入配置 (--mcp stdio)"),
                                    )
                                    .children(targets.iter().enumerate().map(|(i, (t, lbl))| {
                                        let active = self.mcp_snippet_target == *t;
                                        let tv = *t;
                                        div()
                                            .id(("mcp-tgt", i))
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
                                                this.mcp_snippet_target = tv;
                                                cx.notify();
                                            }))
                                            .child(*lbl)
                                    })),
                            )
                            .child(
                                Button::new("mcp-copy-cfg")
                                    .primary()
                                    .xsmall()
                                    .icon(IconName::Copy)
                                    .label("复制配置")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            snippet_copy.clone(),
                                        ));
                                        this.set_banner("已复制 MCP 配置片段到剪贴板", false, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .p_3()
                            .rounded(px(6.))
                            .bg(p.term_bg)
                            .font_family("Cascadia Mono")
                            .text_size(px(11.5))
                            .text_color(p.term_fg)
                            .child(snippet),
                    ),
            )
            // Audit Log Table
            .child(
                section_card(p)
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
                                    .child(format!("执行与 MCP 审计日志 ({})", self.audits.len())),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(div().w(px(220.)).child(Input::new(&self.audit_alias_filter).xsmall()))
                                    .child(
                                        Button::new("audit-filter-btn")
                                            .xsmall()
                                            .label("筛选")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.reload_audits(cx);
                                            })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .border_1()
                            .border_color(p.border)
                            .rounded(px(6.))
                            .child(
                                div()
                                    .px_3()
                                    .py_1p5()
                                    .bg(p.surface_subtle)
                                    .border_b_1()
                                    .border_color(p.border)
                                    .flex()
                                    .items_center()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink_2)
                                    .child(div().w(px(140.)).flex_shrink_0().pr_2().child("时间"))
                                    .child(div().w(px(70.)).flex_shrink_0().pr_2().child("来源"))
                                    .child(div().w(px(140.)).flex_shrink_0().pr_2().child("别名 / 工具"))
                                    .child(div().flex_1().min_w_0().pr_2().child("脱敏语句 / 操作摘要"))
                                    .child(div().w(px(108.)).flex_shrink_0().pr_2().child("决策"))
                                    .child(div().w(px(64.)).flex_shrink_0().text_right().child("耗时")),
                            )
                            .children(self.audits.iter().take(60).map(|a| {
                                let dec_c = match a.decision.as_str() {
                                    "Denied" | "Blocked" => p.danger,
                                    "ApprovedOnce" | "ApprovedSession" => p.warn,
                                    _ => p.success,
                                };
                                let short_ts: String = a.timestamp.chars().take(19).collect();
                                div()
                                    .px_3()
                                    .py_1p5()
                                    .border_b_1()
                                    .border_color(p.border)
                                    .flex()
                                    .items_center()
                                    .text_size(px(11.5))
                                    .child(
                                        div()
                                            .w(px(140.))
                                            .flex_shrink_0()
                                            .pr_2()
                                            .font_family("Cascadia Mono")
                                            .text_color(p.ink_3)
                                            .child(short_ts),
                                    )
                                    .child(
                                        div()
                                            .w(px(70.))
                                            .flex_shrink_0()
                                            .pr_2()
                                            .flex()
                                            .items_center()
                                            .child(pill_badge(
                                                p,
                                                a.source.clone(),
                                                if a.source == "mcp" { p.accent } else { p.ink_2 },
                                            )),
                                    )
                                    .child(
                                        div()
                                            .w(px(140.))
                                            .flex_shrink_0()
                                            .pr_2()
                                            .truncate()
                                            .child(format!("{} · {}", a.alias, a.tool)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .pr_2()
                                            .font_family("Cascadia Mono")
                                            .text_color(p.ink_2)
                                            .truncate()
                                            .child(a.action_summary.clone()),
                                    )
                                    .child(
                                        div()
                                            .w(px(108.))
                                            .flex_shrink_0()
                                            .pr_2()
                                            .flex()
                                            .items_center()
                                            .child(pill_badge(
                                                p,
                                                a.decision.clone(),
                                                dec_c,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .w(px(64.))
                                            .flex_shrink_0()
                                            .text_right()
                                            .font_family("Cascadia Mono")
                                            .text_color(p.ink_3)
                                            .child(format!("{} ms", a.elapsed_ms)),
                                    )
                            })),
                    ),
            )
    }
}
