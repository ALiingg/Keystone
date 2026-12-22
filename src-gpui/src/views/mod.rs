pub mod connections;
pub mod database;
pub mod mcp_audit;
pub mod overview;
pub mod settings;
pub mod ssh;

use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::{Icon, IconName, Sizable, TitleBar};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::{KeystoneApp, NavTab};
use crate::motion::{
    IconMotionKind, animate_f32, breathing_dot, ease_enter, ease_move, ease_out,
};
use crate::theme::ArgusPalette;

impl Render for KeystoneApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let reduced = self.is_reduced_motion(cx);
        self.icon_motions.set_reduced(reduced);

        let pending_count = self.pending_approvals.len();
        let tunnel_count = self.active_tunnels.len();

        let main_body = match self.active_tab {
            NavTab::Overview => self.render_overview(&p, cx).into_any_element(),
            NavTab::Connections => self.render_connections(&p, window, cx).into_any_element(),
            NavTab::Database => self.render_database(&p, window, cx).into_any_element(),
            NavTab::SshTerminal => self.render_ssh(&p, window, cx).into_any_element(),
            NavTab::McpAudit => self.render_mcp_audit(&p, cx).into_any_element(),
            NavTab::Settings => self.render_settings(&p, window, cx).into_any_element(),
        };

        // Argus-style Fluent page entrance: smooth 12px upward glide + opacity ramp on tab switch
        let page_container = div().size_full().child(main_body);
        let animated_page = if reduced {
            page_container.into_any_element()
        } else {
            page_container
                .with_animation(
                    ElementId::NamedInteger("page-enter".into(), self.page_seq),
                    Animation::new(Duration::from_millis(220)).with_easing(ease_enter),
                    |el, delta| {
                        let lift = 12.0 * (1.0 - delta);
                        el.mt(px(lift)).opacity(0.25 + 0.75 * delta)
                    },
                )
                .into_any_element()
        };

        let mut root = div()
            .id("keystone-root")
            .size_full()
            .flex()
            .flex_col()
            .bg(p.window_bg)
            .text_color(p.ink)
            .font_family("Segoe UI Variable Text")
            .text_size(px(13.))
            .relative()
            // Top Argus-style Fluent TitleBar
            .child(self.render_title_bar(&p, tunnel_count, pending_count, cx))
            // Urgent MCP Approval Bar visible from any tab (animated slide + breathing dot)
            .when(pending_count > 0 && self.active_tab != NavTab::McpAudit, |el| {
                let first = self.pending_approvals[0].clone();
                let bar = div()
                    .w_full()
                    .px_4()
                    .py_2()
                    .bg(p.warn_soft)
                    .border_b_1()
                    .border_color(p.warn)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(breathing_dot("urgent-appr-dot", p.warn, !reduced))
                            .child(Icon::new(IconName::Bell).size(px(15.)).text_color(p.warn))
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.ink)
                                    .child(format!(
                                        "待审批 AI (MCP) 请求 ({pending_count})：{} → [{}] {}",
                                        first.tool, first.alias, first.reason
                                    )),
                            ),
                    )
                    .child(
                        Button::new("goto-approvals-banner")
                            .primary()
                            .xsmall()
                            .label("立即前往审批")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.switch_tab(NavTab::McpAudit, cx);
                            })),
                    );
                el.child(if reduced {
                    bar.into_any_element()
                } else {
                    bar.with_animation(
                        "urgent-appr-enter",
                        Animation::new(Duration::from_millis(200)).with_easing(ease_out),
                        |el, d| el.opacity(d).mt(px(-6. * (1. - d))),
                    )
                    .into_any_element()
                })
            })
            // Toast / status banner with smooth slide-in
            .when_some(self.status_banner.clone(), |el, (msg, is_err)| {
                let bg = if is_err { p.danger_soft } else { p.accent_soft };
                let fg = if is_err { p.danger } else { p.accent };
                let toast = div()
                    .w_full()
                    .px_4()
                    .py_1p5()
                    .bg(bg)
                    .border_b_1()
                    .border_color(p.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(div().text_size(px(12.)).text_color(fg).child(msg))
                    .child(
                        Button::new("dismiss-banner")
                            .ghost()
                            .xsmall()
                            .label("关闭")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.status_banner = None;
                                cx.notify();
                            })),
                    );
                el.child(if reduced {
                    toast.into_any_element()
                } else {
                    toast
                        .with_animation(
                            ElementId::NamedInteger("banner-in".into(), self.banner_seq),
                            Animation::new(Duration::from_millis(180)).with_easing(ease_out),
                            |el, d| el.opacity(d).mt(px(-5. * (1. - d))),
                        )
                        .into_any_element()
                })
            })
            // Center Workspace: Smoothly animated Argus Left Navigation Rail + Animated Page
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_row()
                    .child(self.render_sidebar(&p, pending_count, reduced, window, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .bg(p.window_bg)
                            .child(animated_page),
                    ),
            )
            // Bottom Argus-style Status Bar
            .child(self.render_status_bar(&p, tunnel_count, pending_count, reduced, cx));

        // Connection Add/Edit Modal Overlay (with Argus backdrop fade & card lift)
        if self.form.open {
            root = root.child(self.render_connection_form_modal(&p, reduced, cx));
        }

        // Local Config Import Modal Overlay
        if self.import_modal_open {
            root = root.child(self.render_import_modal(&p, reduced, cx));
        }

        root
    }
}

impl KeystoneApp {
    fn render_title_bar(
        &self,
        p: &ArgusPalette,
        tunnel_count: usize,
        pending_count: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let reduced = self.is_reduced_motion(cx);
        let theme_icon = self.icon_motions.render_icon(
            "tb-theme",
            if p.is_dark { "sun" } else { "moon" },
            if p.is_dark { IconName::Sun } else { IconName::Moon },
            IconMotionKind::Swing(180.0),
            p.ink_2,
            px(14.),
        );
        let insp_icon = self.icon_motions.render_icon(
            "tb-insp",
            "panel-right",
            IconName::PanelRight,
            IconMotionKind::Nudge(2.0, 0.0),
            if self.show_inspector { p.accent } else { p.ink_2 },
            px(14.),
        );
        let nav_icon = self.icon_motions.render_icon(
            "tb-nav",
            "nav-toggle",
            IconName::GalleryVerticalEnd,
            IconMotionKind::Pop,
            p.ink_2,
            px(14.),
        );

        TitleBar::new()
            .bg(p.chrome_bg)
            .border_b_1()
            .border_color(p.border)
            .child(
                div()
                    .w_full()
                    .px_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    // Left brand + animated nav collapse button
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("tb-nav-btn")
                                    .relative()
                                    .size(px(26.))
                                    .rounded(px(5.))
                                    .hover(|s| s.bg(p.hover_strong))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.nav_expanded = !this.nav_expanded;
                                        cx.notify();
                                    }))
                                    .child(nav_icon)
                                    .child(self.icon_motions.hover_probe("tb-nav")),
                            )
                            .child(
                                div()
                                    .w(px(20.))
                                    .h(px(20.))
                                    .rounded(px(5.))
                                    .bg(p.accent)
                                    .text_color(p.on_accent)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::BOLD)
                                    .child("K"),
                            )
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(13.))
                                    .text_color(p.ink)
                                    .child("Keystone"),
                            )
                            .child(
                                div()
                                    .px_1p5()
                                    .py(px(1.))
                                    .rounded(px(4.))
                                    .bg(p.layer_strong)
                                    .border_1()
                                    .border_color(p.border)
                                    .text_size(px(10.))
                                    .text_color(p.ink_2)
                                    .child("DB · SSH · MCP"),
                            ),
                    )
                    // Center Argus-style global search bar
                    .child(
                        div()
                            .w(px(340.))
                            .max_w(px(460.))
                            .child(Input::new(&self.global_search).xsmall()),
                    )
                    // Right quick status pills & Argus-animated icon buttons
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .px_2()
                                    .py(px(2.))
                                    .rounded(px(10.))
                                    .bg(if tunnel_count > 0 { p.success_soft } else { p.layer })
                                    .border_1()
                                    .border_color(p.border)
                                    .child(breathing_dot(
                                        "tb-tun-dot",
                                        if tunnel_count > 0 { p.success } else { p.ink_3 },
                                        tunnel_count > 0 && !reduced,
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(if tunnel_count > 0 {
                                                p.success
                                            } else {
                                                p.ink_2
                                            })
                                            .child(format!("隧道 {tunnel_count}")),
                                    ),
                            )
                            .child(
                                div()
                                    .id("tb-mcp-pill")
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .px_2()
                                    .py(px(2.))
                                    .rounded(px(10.))
                                    .bg(if pending_count > 0 { p.warn_soft } else { p.accent_soft })
                                    .border_1()
                                    .border_color(if pending_count > 0 {
                                        Hsla::from(p.warn)
                                    } else {
                                        p.border
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.switch_tab(NavTab::McpAudit, cx);
                                    }))
                                    .child(breathing_dot(
                                        "tb-mcp-dot",
                                        if pending_count > 0 { p.warn } else { p.accent },
                                        pending_count > 0 && !reduced,
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(if pending_count > 0 {
                                                p.warn
                                            } else {
                                                p.accent
                                            })
                                            .child(if pending_count > 0 {
                                                format!("待审批 {pending_count}")
                                            } else {
                                                "MCP 就绪".into()
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("toggle-inspector-btn")
                                    .relative()
                                    .size(px(26.))
                                    .rounded(px(5.))
                                    .hover(|s| s.bg(p.hover_strong))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_inspector = !this.show_inspector;
                                        cx.notify();
                                    }))
                                    .child(insp_icon)
                                    .child(self.icon_motions.hover_probe("tb-insp")),
                            )
                            .child(
                                div()
                                    .id("toggle-theme-btn")
                                    .relative()
                                    .size(px(26.))
                                    .rounded(px(5.))
                                    .hover(|s| s.bg(p.hover_strong))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.toggle_theme(window, cx);
                                    }))
                                    .child(theme_icon)
                                    .child(self.icon_motions.hover_probe("tb-theme")),
                            ),
                    ),
            )
    }

    fn render_sidebar(
        &self,
        p: &ArgusPalette,
        pending_count: usize,
        reduced: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // Smooth Argus sidebar width transition (184px <-> 52px)
        let target_w = if self.nav_expanded { 184.0 } else { 52.0 };
        let width_f = animate_f32("nav-rail-width", target_w, 220, ease_move, reduced, window, cx);
        let label_op = animate_f32(
            "nav-label-opacity",
            if self.nav_expanded { 1.0 } else { 0.0 },
            167,
            ease_out,
            reduced,
            window,
            cx,
        );
        let show_labels = width_f > 76.0;

        let items: &[(NavTab, &str, &'static str, IconName, IconMotionKind, Option<usize>)] = &[
            (NavTab::Overview, "总览", "cpu", IconName::Cpu, IconMotionKind::Pop, None),
            (
                NavTab::Connections,
                "凭据与连接",
                "hd",
                IconName::HardDrive,
                IconMotionKind::Pop,
                Some(self.connections.len()),
            ),
            (NavTab::Database, "数据库工作台", "db", IconName::Frame, IconMotionKind::Pop, None),
            (NavTab::SshTerminal, "SSH 与 SFTP", "ssh", IconName::Globe, IconMotionKind::Swing(14.0), None),
            (
                NavTab::McpAudit,
                "MCP 与审计",
                "mcp",
                IconName::Bot,
                IconMotionKind::Swing(16.0),
                if pending_count > 0 {
                    Some(pending_count)
                } else {
                    None
                },
            ),
        ];

        // Argus signature sliding 3x16 vertical navigation accent indicator!
        // Each item is 34px tall with 4px gap (38px stride); pill is centered at +9px.
        let top_selected_idx = items.iter().position(|(t, ..)| *t == self.active_tab);
        let target_pill_y = top_selected_idx
            .map(|idx| (idx as f32) * 38.0 + 9.0)
            .unwrap_or(0.0);
        let pill_y = animate_f32(
            "nav-indicator-y",
            target_pill_y,
            250,
            ease_move,
            reduced,
            window,
            cx,
        );
        let top_pill_op = animate_f32(
            "nav-indicator-top-op",
            if top_selected_idx.is_some() { 1.0 } else { 0.0 },
            167,
            ease_out,
            reduced,
            window,
            cx,
        );
        let settings_pill_op = animate_f32(
            "nav-indicator-set-op",
            if self.active_tab == NavTab::Settings { 1.0 } else { 0.0 },
            167,
            ease_out,
            reduced,
            window,
            cx,
        );

        let mut nav_els = Vec::with_capacity(items.len());
        for (tab, label, key, icon, motion_kind, badge) in items {
            nav_els.push(
                self.render_nav_item(
                    p,
                    *tab,
                    label,
                    key,
                    icon.clone(),
                    *motion_kind,
                    *badge,
                    show_labels,
                    label_op,
                    cx,
                )
                .into_any_element(),
            );
        }

        div()
            .w(px(width_f))
            .h_full()
            .flex_shrink_0()
            .overflow_hidden()
            .bg(p.chrome_bg)
            .border_r_1()
            .border_color(p.border)
            .p_1p5()
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .children(nav_els)
                    // Floating Argus gliding 3x16 indicator bar
                    .child(
                        div()
                            .absolute()
                            .left(px(4.))
                            .top(px(pill_y))
                            .w(px(3.))
                            .h(px(16.))
                            .rounded(px(2.))
                            .bg(Hsla::from(p.accent).opacity(top_pill_op)),
                    ),
            )
            .child(
                div()
                    .relative()
                    .pt_2()
                    .border_t_1()
                    .border_color(p.border)
                    .child(self.render_nav_item(
                        p,
                        NavTab::Settings,
                        "设置",
                        "settings",
                        IconName::Settings2,
                        // Exact Argus gear 60° symmetry spin!
                        IconMotionKind::Spin(-60.0),
                        None,
                        show_labels,
                        label_op,
                        cx,
                    ))
                    .child(
                        div()
                            .absolute()
                            .left(px(4.))
                            .top(px(17.))
                            .w(px(3.))
                            .h(px(16.))
                            .rounded(px(2.))
                            .bg(Hsla::from(p.accent).opacity(settings_pill_op)),
                    ),
            )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_nav_item(
        &self,
        p: &ArgusPalette,
        tab: NavTab,
        label: &'static str,
        icon_key: &'static str,
        icon: IconName,
        motion_kind: IconMotionKind,
        badge: Option<usize>,
        show_labels: bool,
        label_op: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.active_tab == tab;
        let bg = if active { p.layer_strong } else { hsla(0., 0., 0., 0.) };
        let fg = if active { p.ink } else { p.ink_2 };
        let control_key = SharedString::from(format!("nav-{icon_key}"));

        let glyph = self.icon_motions.render_icon(
            control_key.clone(),
            icon_key,
            icon,
            motion_kind,
            if active { p.accent } else { p.ink_2 },
            px(15.),
        );

        div()
            .id(("nav-tab", tab as usize))
            .relative()
            .w_full()
            .h(px(34.))
            .pl(px(12.))
            .pr_2()
            .rounded(px(6.))
            .bg(bg)
            .hover(|s| s.bg(p.hover))
            .cursor_pointer()
            .flex()
            .items_center()
            .justify_between()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.switch_tab(tab, cx);
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2p5()
                    .child(glyph)
                    .when(show_labels, |el| {
                        el.child(
                            div()
                                .text_size(px(13.))
                                .font_weight(if active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(fg)
                                .opacity(label_op)
                                .truncate()
                                .child(label),
                        )
                    }),
            )
            .when(show_labels, |el| {
                el.when_some(badge, |el, count| {
                    let is_pending = tab == NavTab::McpAudit && !self.pending_approvals.is_empty();
                    el.child(
                        div()
                            .px_1p5()
                            .py(px(1.))
                            .rounded(px(10.))
                            .bg(if is_pending { p.warn_soft } else { p.layer })
                            .text_size(px(11.))
                            .text_color(if is_pending { p.warn } else { p.ink_3 })
                            .opacity(label_op)
                            .child(count.to_string()),
                    )
                })
            })
            .child(self.icon_motions.hover_probe(control_key))
    }

    fn render_status_bar(
        &self,
        p: &ArgusPalette,
        tunnel_count: usize,
        pending_count: usize,
        reduced: bool,
        _cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let ipc_label = match self.ipc_port {
            Some(port) => format!("审批桥 127.0.0.1:{port}"),
            None => "审批桥未监听".into(),
        };
        div()
            .w_full()
            .h(px(26.))
            .px_3()
            .bg(p.chrome_bg)
            .border_t_1()
            .border_color(p.border)
            .flex()
            .items_center()
            .justify_between()
            .text_size(px(11.))
            .text_color(p.ink_2)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child("DPAPI 凭据库已解锁")
                    .child(format!("连接总数 {}", self.connections.len()))
                    .child(format!("活跃隧道 {tunnel_count}"))
                    .child(format!("审计记录 {}", self.audits.len())),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(if reduced { "减弱动效" } else { "Argus Fluent 动效" })
                    .child(if pending_count > 0 {
                        format!("⚠ 待审批 MCP: {pending_count}")
                    } else {
                        "MCP 安全守卫正常".into()
                    })
                    .child(ipc_label),
            )
    }
}

pub fn pill_badge(p: &ArgusPalette, text: impl Into<SharedString>, color: Rgba) -> impl IntoElement {
    let soft = Hsla {
        a: if p.is_dark { 0.16 } else { 0.11 },
        ..Hsla::from(color)
    };
    div()
        .px_2()
        .py(px(2.))
        .rounded(px(10.))
        .bg(soft)
        .border_1()
        .border_color(Hsla {
            a: 0.28,
            ..Hsla::from(color)
        })
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .child(text.into())
}

pub fn section_card(p: &ArgusPalette) -> Div {
    div()
        .rounded(px(8.))
        .bg(p.card_bg)
        .border_1()
        .border_color(p.border)
}
