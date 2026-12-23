pub mod connections;
pub mod database;
pub mod mcp_audit;
pub mod overview;
pub mod settings;
pub mod ssh;
pub mod terminal_view;

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, GlobalState, Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use keystone_vault::ConnectionKind;

use crate::app::{ContextMenuState, ContextMenuTarget, GlobalTab, KeystoneApp, NavTab};
use crate::motion::{
    IconMotionKind, animate_f32, breathing_dot, ease_enter, ease_move, ease_out,
    progress_sweep_bar,
};
use crate::terminal::find_terminal_theme;
use crate::theme::ArgusPalette;
use crate::updater::{CURRENT_VERSION, UpdatePhase};

const CAPTION_BTN_W: f32 = 46.0;
const CAPTION_BTN_H: f32 = 32.0;

fn app_icon_image() -> Arc<gpui_kit::Image> {
    static ICON: OnceLock<Arc<gpui_kit::Image>> = OnceLock::new();
    ICON.get_or_init(|| {
        Arc::new(gpui_kit::Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../../../resources/icons/titlebar-64.png").to_vec(),
        ))
    })
    .clone()
}

impl Render for KeystoneApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette();
        let reduced = self.is_reduced_motion(cx);
        self.icon_motions.set_reduced(reduced);

        let pending_count = self.pending_approvals.len();
        let tunnel_count = self.active_tunnels.len();
        let in_workspace = self.global_tab == GlobalTab::Workspace;

        let center_content = match self.global_tab {
            GlobalTab::Workspace => {
                let main_body = match self.active_tab {
                    NavTab::Overview => self.render_overview(&p, cx).into_any_element(),
                    NavTab::Vaults => self.render_vaults(&p, window, cx).into_any_element(),
                    NavTab::Tunnels => self.render_tunnels_page(&p, cx).into_any_element(),
                    NavTab::McpAudit => self.render_mcp_audit(&p, cx).into_any_element(),
                    NavTab::Settings => self.render_settings(&p, window, cx).into_any_element(),
                };
                let page_container = div().size_full().child(main_body);
                let animated_page = if reduced {
                    page_container.into_any_element()
                } else {
                    page_container
                        .with_animation(
                            ElementId::NamedInteger("page-enter".into(), self.page_seq),
                            Animation::new(Duration::from_millis(200)).with_easing(ease_enter),
                            |el, delta| {
                                let lift = 10.0 * (1.0 - delta);
                                el.mt(px(lift)).opacity(0.28 + 0.72 * delta)
                            },
                        )
                        .into_any_element()
                };
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_row()
                    .child(self.render_sidebar(&p, pending_count, tunnel_count, reduced, window, cx))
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
                    )
                    .into_any_element()
            }
            GlobalTab::Terminal(tid) => div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .child(self.render_fullbleed_terminal(&p, tid, window, cx))
                .into_any_element(),
            GlobalTab::Database(did) => div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .bg(p.window_bg)
                .child(self.render_fullbleed_db_tab(&p, did, window, cx))
                .into_any_element(),
            GlobalTab::Sftp(sid) => div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_hidden()
                .flex()
                .flex_col()
                .bg(p.window_bg)
                .child(self.render_ssh_sftp_tab(&p, sid, cx))
                .into_any_element(),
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
            .track_focus(&self.root_focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let ks = &ev.keystroke;
                let ctrl = ks.modifiers.control;
                let shift = ks.modifiers.shift;
                let key = ks.key.as_str();

                // Command Palette navigation when open
                if this.cmd_palette_open {
                    if key == "escape" {
                        this.cmd_palette_open = false;
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    if key == "down" {
                        let max_n = this.command_palette_matches(cx).len().saturating_sub(1);
                        this.cmd_palette_idx = (this.cmd_palette_idx + 1).min(max_n);
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    if key == "up" {
                        this.cmd_palette_idx = this.cmd_palette_idx.saturating_sub(1);
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                }

                // Escape closes top-most overlay/menu
                if key == "escape" {
                    if this.context_menu.take().is_some() {
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    if this.ssh_pw_prompt.take().is_some() {
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    if this.confirm_delete.take().is_some() {
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    if this.form.open {
                        this.form.open = false;
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    if this.import_modal_open {
                        this.import_modal_open = false;
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                }

                // Ctrl+K -> Global Command Palette
                if ctrl && !shift && key.eq_ignore_ascii_case("k") {
                    if this.cmd_palette_open {
                        this.cmd_palette_open = false;
                        cx.notify();
                    } else {
                        this.open_command_palette(window, cx);
                    }
                    cx.stop_propagation();
                    return;
                }

                // Ctrl+W -> Close active non-workspace tab
                if ctrl && !shift && key.eq_ignore_ascii_case("w") {
                    if this.global_tab != GlobalTab::Workspace {
                        this.close_active_global_tab(cx);
                        cx.stop_propagation();
                        return;
                    }
                }

                // Ctrl+Tab / Ctrl+Shift+Tab -> Cycle global tabs
                if ctrl && key == "tab" {
                    this.cycle_global_tab(shift, window, cx);
                    cx.stop_propagation();
                    return;
                }

                // Ctrl+1..9 -> Jump to Nth global tab
                if ctrl && !shift && key.len() == 1 {
                    if let Some(digit) = key.chars().next().and_then(|c| c.to_digit(10)) {
                        if (1..=9).contains(&digit) {
                            let tabs = this.ordered_global_tabs();
                            if let Some(&target) = tabs.get((digit - 1) as usize) {
                                this.switch_global_tab(target, window, cx);
                                cx.stop_propagation();
                            }
                        }
                    }
                }
            }))
            // Custom 40px Windows 11 Top Tab Title Bar (Argus caption.rs architecture)
            .child(self.render_title_bar(&p, tunnel_count, pending_count, in_workspace, window, cx))
            // Auto-Update Notification Bar (visible when an update is available / downloading / ready)
            .when_some(self.render_update_banner(&p, reduced, cx), |el, bar| {
                el.child(bar)
            })
            // Urgent MCP Approval Bar visible from any tab
            .when(
                pending_count > 0 && !(in_workspace && self.active_tab == NavTab::McpAudit),
                |el| {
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
                },
            )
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
            // Center Workspace / Full-Bleed Terminal / Full-Bleed DB / Full-Bleed SFTP
            .child(center_content)
            // Bottom Argus-style Status Bar (hidden in full-bleed terminal mode like Termius!)
            .when(in_workspace, |el| {
                el.child(self.render_status_bar(&p, tunnel_count, pending_count, reduced, cx))
            });

        // Connection Add/Edit Modal Overlay
        if self.form.open {
            root = root.child(self.render_connection_form_modal(&p, reduced, cx));
        }

        // Local Config Import Modal Overlay
        if self.import_modal_open {
            root = root.child(self.render_import_modal(&p, reduced, cx));
        }

        // Delete Confirmation Modal Overlay
        if let Some(target) = self.confirm_delete.clone() {
            root = root.child(self.render_delete_confirm_modal(&p, target, reduced, cx));
        }

        // Focused SSH Password Prompt Overlay
        if self.ssh_pw_prompt.is_some() {
            root = root.child(self.render_ssh_pw_prompt_modal(&p, reduced, cx));
        }

        // Ctrl+K Global Command Palette Overlay
        if self.cmd_palette_open {
            root = root.child(self.render_command_palette(&p, reduced, cx));
        }

        // Argus Fluent Floating Context Menu Overlay (topmost)
        if let Some(menu) = self.context_menu.clone() {
            root = root.child(self.render_context_menu(&p, menu, reduced, window, cx));
        }

        root
    }
}

impl KeystoneApp {
    fn render_update_banner(
        &self,
        p: &ArgusPalette,
        reduced: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.update_banner_dismissed {
            return None;
        }
        match &self.update_phase {
            UpdatePhase::Available(info) => {
                let ver = info.version.clone();
                let bar = div()
                    .w_full()
                    .px_4()
                    .py_1p5()
                    .bg(p.accent_soft)
                    .border_b_1()
                    .border_color(Hsla::from(p.accent))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(breathing_dot("upd-avail-dot", p.accent, !reduced))
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.ink)
                                    .child(format!(
                                        "发现新版本 Keystone v{ver}（当前 v{CURRENT_VERSION}）"
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Button::new("upd-banner-notes")
                                    .xsmall()
                                    .label("更新详情")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.switch_tab(NavTab::Settings, cx);
                                    })),
                            )
                            .child(
                                Button::new("upd-banner-dl")
                                    .primary()
                                    .xsmall()
                                    .label("立即下载更新")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.start_update_download(cx);
                                    })),
                            )
                            .child(
                                Button::new("upd-banner-later")
                                    .ghost()
                                    .xsmall()
                                    .label("稍后")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.update_banner_dismissed = true;
                                        cx.notify();
                                    })),
                            ),
                    );
                Some(bar.into_any_element())
            }
            UpdatePhase::Downloading {
                info,
                downloaded,
                total,
            } => {
                let pct = total
                    .filter(|&t| t > 0)
                    .map(|t| ((*downloaded as f64 / t as f64) * 100.0).min(100.0))
                    .unwrap_or(0.0);
                let dl_mb = *downloaded as f64 / (1024.0 * 1024.0);
                let label = match total {
                    Some(t) if *t > 0 => format!(
                        "正在下载 Keystone v{}：{:.1} / {:.1} MB ({:.0}%)",
                        info.version,
                        dl_mb,
                        *t as f64 / (1024.0 * 1024.0),
                        pct
                    ),
                    _ => format!("正在下载 Keystone v{}：{:.1} MB ...", info.version, dl_mb),
                };
                Some(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .w_full()
                                .px_4()
                                .py_1p5()
                                .bg(p.accent_soft)
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(div().text_size(px(12.)).text_color(p.accent).child(label))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(p.ink_3)
                                        .child("HTTPS 加密下载并自动校验 SHA-256"),
                                ),
                        )
                        .child(progress_sweep_bar("upd-dl-sweep", p.accent))
                        .into_any_element(),
                )
            }
            UpdatePhase::ReadyToInstall {
                info,
                verified_sha256,
                ..
            } => {
                let ver = info.version.clone();
                let badge = if *verified_sha256 {
                    "SHA-256 校验通过"
                } else {
                    "下载完成"
                };
                Some(
                    div()
                        .w_full()
                        .px_4()
                        .py_1p5()
                        .bg(p.success_soft)
                        .border_b_1()
                        .border_color(Hsla::from(p.success))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(breathing_dot("upd-ready-dot", p.success, !reduced))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.ink)
                                        .child(format!(
                                            "Keystone v{ver} 更新包已就绪（{badge}）"
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    Button::new("upd-banner-install")
                                        .primary()
                                        .xsmall()
                                        .label("立即重启并更新")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.install_ready_update(cx);
                                        })),
                                )
                                .child(
                                    Button::new("upd-banner-hide-ready")
                                        .ghost()
                                        .xsmall()
                                        .label("稍后")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.update_banner_dismissed = true;
                                            cx.notify();
                                        })),
                                ),
                        )
                        .into_any_element(),
                )
            }
            _ => None,
        }
    }

    /// Custom 40px Windows 11 Top Tab TitleBar following Argus `caption.rs` architecture:
    /// - Left tab strip & right quick controls are pure client area (100% crisp clickability).
    /// - Only the middle empty spacer uses `WindowControlArea::Drag`.
    /// - Rightmost 3 caption buttons are native 46×32 `WindowControlArea::Min/Max/Close`.
    /// - Automatically harmonizes chrome color with the active terminal theme on Terminal tabs!
    fn render_title_bar(
        &self,
        p: &ArgusPalette,
        tunnel_count: usize,
        pending_count: usize,
        in_workspace: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let reduced = self.is_reduced_motion(cx);
        let on_terminal = matches!(self.global_tab, GlobalTab::Terminal(_));
        let on_db = matches!(self.global_tab, GlobalTab::Database(_));

        // Harmonize titlebar chrome with active terminal theme for seamless Termius look
        let (bar_bg, bar_border, ink, ink_2, tab_idle_bg, tab_active_bg, tab_hover_bg) =
            if on_terminal {
                let tt = find_terminal_theme(&self.settings.terminal_theme);
                let idle = if tt.is_light {
                    hsla(0., 0., 0., 0.04)
                } else {
                    hsla(0., 0., 1., 0.05)
                };
                let act = if tt.is_light {
                    hsla(0., 0., 1., 0.92)
                } else {
                    Hsla::from(rgb(tt.bg))
                };
                let hov = if tt.is_light {
                    hsla(0., 0., 0., 0.08)
                } else {
                    hsla(0., 0., 1., 0.11)
                };
                let fg_dim = if tt.is_light {
                    rgb(0x5b5f6d)
                } else {
                    rgb(0x9aa8bd)
                };
                (
                    rgb(tt.chrome_bg),
                    Hsla::from(rgb(tt.chrome_border)),
                    rgb(tt.fg),
                    fg_dim,
                    idle,
                    act,
                    hov,
                )
            } else {
                (
                    p.chrome_bg,
                    p.border,
                    p.ink,
                    p.ink_2,
                    p.layer,
                    p.layer_strong,
                    p.hover_strong,
                )
            };

        let theme_icon = self.icon_motions.render_icon(
            "tb-theme",
            if p.is_dark { "sun" } else { "moon" },
            if p.is_dark { IconName::Sun } else { IconName::Moon },
            IconMotionKind::Swing(180.0),
            ink_2,
            px(14.),
        );
        let insp_icon = self.icon_motions.render_icon(
            "tb-insp",
            "panel-right",
            IconName::PanelRight,
            IconMotionKind::Nudge(2.0, 0.0),
            if self.show_inspector { p.accent } else { ink_2 },
            px(14.),
        );
        let nav_icon = self.icon_motions.render_icon(
            "tb-nav",
            "nav-toggle",
            IconName::GalleryVerticalEnd,
            IconMotionKind::Pop,
            ink_2,
            px(14.),
        );

        let mut session_tabs: Vec<AnyElement> = Vec::new();

        // Terminal tabs
        for t in &self.ssh_term_tabs {
            let tid = t.id;
            let active = self.global_tab == GlobalTab::Terminal(tid);
            let online = t.session.is_some();
            session_tabs.push(
                div()
                    .id(("gtab-term", tid as usize))
                    .h(px(28.))
                    .px_2p5()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .bg(if active { tab_active_bg } else { tab_idle_bg })
                    .border_1()
                    .border_color(if active { Hsla::from(p.accent) } else { bar_border })
                    .hover(move |s| s.bg(if active { tab_active_bg } else { tab_hover_bg }))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.switch_global_tab(GlobalTab::Terminal(tid), window, cx);
                    }))
                    .child(breathing_dot(
                        ("gtab-tdot", tid as usize),
                        if online {
                            p.success
                        } else if t.connecting {
                            p.warn
                        } else {
                            p.ink_3
                        },
                        online && !reduced,
                    ))
                    .child(
                        div()
                            .font_family("Cascadia Mono")
                            .text_size(px(12.))
                            .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                            .text_color(if active { ink } else { ink_2 })
                            .max_w(px(140.))
                            .truncate()
                            .child(format!(">_ {}", t.alias)),
                    )
                    .child(
                        div()
                            .id(("gtab-tclose", tid as usize))
                            .ml_1()
                            .px_1()
                            .rounded(px(4.))
                            .hover(|s| s.bg(p.danger_soft).text_color(p.danger))
                            .text_size(px(10.5))
                            .text_color(ink_2)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.ssh_close_terminal_tab(tid, cx);
                            }))
                            .child("✕"),
                    )
                    .into_any_element(),
            );
        }

        // Database tabs
        for d in &self.db_tabs {
            let did = d.id;
            let active = self.global_tab == GlobalTab::Database(did);
            session_tabs.push(
                div()
                    .id(("gtab-db", did as usize))
                    .h(px(28.))
                    .px_2p5()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .bg(if active { tab_active_bg } else { tab_idle_bg })
                    .border_1()
                    .border_color(if active { Hsla::from(p.cyan) } else { bar_border })
                    .hover(move |s| s.bg(if active { tab_active_bg } else { tab_hover_bg }))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.switch_global_tab(GlobalTab::Database(did), window, cx);
                    }))
                    .child(
                        Icon::new(IconName::Frame)
                            .size(px(12.))
                            .text_color(if active { p.cyan } else { ink_2 }),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                            .text_color(if active { ink } else { ink_2 })
                            .max_w(px(140.))
                            .truncate()
                            .child(format!("DB · {}", d.alias)),
                    )
                    .child(
                        div()
                            .id(("gtab-dclose", did as usize))
                            .ml_1()
                            .px_1()
                            .rounded(px(4.))
                            .hover(|s| s.bg(p.danger_soft).text_color(p.danger))
                            .text_size(px(10.5))
                            .text_color(ink_2)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.db_close_tab(did, cx);
                            }))
                            .child("✕"),
                    )
                    .into_any_element(),
            );
        }

        // SFTP tabs
        for s in &self.ssh_sftp_tabs {
            let sid = s.id;
            let active = self.global_tab == GlobalTab::Sftp(sid);
            session_tabs.push(
                div()
                    .id(("gtab-sftp", sid as usize))
                    .h(px(28.))
                    .px_2p5()
                    .rounded(px(6.))
                    .cursor_pointer()
                    .bg(if active { tab_active_bg } else { tab_idle_bg })
                    .border_1()
                    .border_color(if active { Hsla::from(p.warn) } else { bar_border })
                    .hover(move |s| s.bg(if active { tab_active_bg } else { tab_hover_bg }))
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.switch_global_tab(GlobalTab::Sftp(sid), window, cx);
                    }))
                    .child(
                        Icon::new(IconName::FolderOpen)
                            .size(px(12.))
                            .text_color(if active { p.warn } else { ink_2 }),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::NORMAL })
                            .text_color(if active { ink } else { ink_2 })
                            .max_w(px(140.))
                            .truncate()
                            .child(format!("SFTP · {}", s.alias)),
                    )
                    .child(
                        div()
                            .id(("gtab-sclose", sid as usize))
                            .ml_1()
                            .px_1()
                            .rounded(px(4.))
                            .hover(|s| s.bg(p.danger_soft).text_color(p.danger))
                            .text_size(px(10.5))
                            .text_color(ink_2)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.ssh_close_sftp_tab(sid, cx);
                            }))
                            .child("✕"),
                    )
                    .into_any_element(),
            );
        }

        // Native Windows 11 46x32 caption buttons (Argus caption.rs style)
        let theme = cx.theme();
        let cap_hover = if on_terminal {
            tab_hover_bg
        } else {
            theme.secondary_hover
        };
        let cap_press = if on_terminal {
            tab_hover_bg
        } else {
            theme.secondary_active
        };
        let cap_danger = theme.danger;
        let cap_danger_press = theme.danger_active;
        let cap_danger_fg = theme.danger_foreground;

        let native_cap = |id: &'static str, area: WindowControlArea, glyph: IconName, is_close: bool| {
            let h_bg = if is_close { cap_danger } else { cap_hover };
            let p_bg = if is_close { cap_danger_press } else { cap_press };
            let h_fg = if is_close { cap_danger_fg } else { Hsla::from(ink) };
            div()
                .id(id)
                .flex_shrink_0()
                .w(px(CAPTION_BTN_W))
                .h(px(CAPTION_BTN_H))
                .flex()
                .items_center()
                .justify_center()
                .text_color(ink)
                .hover(move |s| s.bg(h_bg).text_color(h_fg))
                .active(move |s| s.bg(p_bg).text_color(h_fg))
                .window_control_area(area)
                .child(Icon::new(glyph).small())
        };

        div()
            .id("keystone-titlebar")
            .w_full()
            .h(px(40.))
            .flex_shrink_0()
            .bg(bar_bg)
            .border_b_1()
            .border_color(bar_border)
            .flex()
            .flex_row()
            .items_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                GlobalState::suppress_text_selection(cx);
            })
            // 1. Left interactive tab strip (PURE client area — NEVER WindowControlArea::Drag!)
            .child(
                div()
                    .h_full()
                    .pl_2()
                    .pr_1()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .when(in_workspace, |el| {
                        el.child(
                            div()
                                .id("tb-nav-btn")
                                .relative()
                                .size(px(28.))
                                .rounded(px(6.))
                                .hover(move |s| s.bg(tab_hover_bg))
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
                    })
                    .child(
                        img(app_icon_image())
                            .size(px(22.))
                            .rounded(px(5.))
                            .flex_shrink_0(),
                    )
                    // Pinned "资产库 / Workspace" tab
                    .child(
                        div()
                            .id("gtab-workspace")
                            .h(px(28.))
                            .px_2p5()
                            .ml_1()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .bg(if in_workspace { tab_active_bg } else { tab_idle_bg })
                            .border_1()
                            .border_color(if in_workspace {
                                Hsla::from(p.accent)
                            } else {
                                bar_border
                            })
                            .hover(move |s| s.bg(if in_workspace { tab_active_bg } else { tab_hover_bg }))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.switch_global_tab(GlobalTab::Workspace, window, cx);
                            }))
                            .child(
                                Icon::new(IconName::HardDrive)
                                    .size(px(12.5))
                                    .text_color(if in_workspace { p.accent } else { ink_2 }),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(if in_workspace {
                                        FontWeight::SEMIBOLD
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(if in_workspace { ink } else { ink_2 })
                                    .child("资产库"),
                            ),
                    )
                    .children(session_tabs)
                    // "+" opens Ctrl+K quick session launcher
                    .child(
                        div()
                            .id("gtab-new-plus")
                            .size(px(28.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .hover(move |s| s.bg(tab_hover_bg).text_color(ink))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(15.))
                            .text_color(ink_2)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_command_palette(window, cx);
                            }))
                            .child("+"),
                    ),
            )
            // 2. Flexible middle Drag Region (native Windows Aero Snap & double-click maximize!)
            .child(
                div()
                    .flex_1()
                    .min_w(px(32.))
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            )
            // 3. Right quick status & action controls (pure client area)
            .child(
                div()
                    .h_full()
                    .pr_2()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    // Ctrl+K Quick Jump pill
                    .child(
                        div()
                            .id("tb-cmdk-pill")
                            .h(px(26.))
                            .px_2p5()
                            .rounded(px(6.))
                            .cursor_pointer()
                            .bg(tab_idle_bg)
                            .border_1()
                            .border_color(bar_border)
                            .hover(move |s| s.bg(tab_hover_bg))
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_command_palette(window, cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(ink_2)
                                    .child("快速直达"),
                            )
                            .child(
                                div()
                                    .font_family("Cascadia Mono")
                                    .text_size(px(10.))
                                    .px_1()
                                    .rounded(px(3.))
                                    .bg(bar_border)
                                    .text_color(ink_2)
                                    .child("Ctrl+K"),
                            ),
                    )
                    // Tunnel count pill
                    .child(
                        div()
                            .id("tb-tun-pill")
                            .h(px(24.))
                            .px_2()
                            .rounded(px(10.))
                            .cursor_pointer()
                            .bg(if tunnel_count > 0 { p.success_soft } else { tab_idle_bg })
                            .border_1()
                            .border_color(bar_border)
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.switch_tab(NavTab::Tunnels, cx);
                            }))
                            .child(breathing_dot(
                                "tb-tun-dot",
                                if tunnel_count > 0 { p.success } else { p.ink_3 },
                                tunnel_count > 0 && !reduced,
                            ))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(if tunnel_count > 0 { p.success } else { ink_2 })
                                    .child(format!("隧道 {tunnel_count}")),
                            ),
                    )
                    // MCP readiness / pending pill
                    .child(
                        div()
                            .id("tb-mcp-pill")
                            .h(px(24.))
                            .px_2()
                            .rounded(px(10.))
                            .cursor_pointer()
                            .bg(if pending_count > 0 { p.warn_soft } else { p.accent_soft })
                            .border_1()
                            .border_color(if pending_count > 0 {
                                Hsla::from(p.warn)
                            } else {
                                bar_border
                            })
                            .flex()
                            .items_center()
                            .gap_1p5()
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
                                    .text_color(if pending_count > 0 { p.warn } else { p.accent })
                                    .child(if pending_count > 0 {
                                        format!("待审批 {pending_count}")
                                    } else {
                                        "MCP 就绪".into()
                                    }),
                            ),
                    )
                    // Inspector toggle (shown in Vaults & Database tabs)
                    .when((in_workspace && self.active_tab == NavTab::Vaults) || on_db, |el| {
                        el.child(
                            div()
                                .id("toggle-inspector-btn")
                                .relative()
                                .size(px(28.))
                                .rounded(px(6.))
                                .hover(move |s| s.bg(tab_hover_bg))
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
                    })
                    // Theme toggle
                    .child(
                        div()
                            .id("toggle-theme-btn")
                            .relative()
                            .size(px(28.))
                            .rounded(px(6.))
                            .hover(move |s| s.bg(tab_hover_bg))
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
            )
            // 4. Native Windows 11 46x32 Caption Buttons flush top-right
            .child(
                div()
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .h(px(CAPTION_BTN_H))
                            .child(native_cap(
                                "win-cap-min",
                                WindowControlArea::Min,
                                IconName::WindowMinimize,
                                false,
                            ))
                            .child(if window.is_maximized() {
                                native_cap(
                                    "win-cap-restore",
                                    WindowControlArea::Max,
                                    IconName::WindowRestore,
                                    false,
                                )
                            } else {
                                native_cap(
                                    "win-cap-max",
                                    WindowControlArea::Max,
                                    IconName::WindowMaximize,
                                    false,
                                )
                            })
                            .child(native_cap(
                                "win-cap-close",
                                WindowControlArea::Close,
                                IconName::WindowClose,
                                true,
                            )),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex_1()
                            .window_control_area(WindowControlArea::Drag),
                    ),
            )
    }

    fn render_sidebar(
        &self,
        p: &ArgusPalette,
        pending_count: usize,
        tunnel_count: usize,
        reduced: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let target_w = if self.nav_expanded { 180.0 } else { 52.0 };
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

        // Zero-duplication 5-item navigation!
        let items: &[(NavTab, &str, &'static str, IconName, IconMotionKind, Option<usize>)] = &[
            (NavTab::Overview, "总览", "cpu", IconName::Cpu, IconMotionKind::Pop, None),
            (
                NavTab::Vaults,
                "资产库",
                "hd",
                IconName::HardDrive,
                IconMotionKind::Pop,
                Some(self.connections.len()),
            ),
            (
                NavTab::Tunnels,
                "端口隧道",
                "tun",
                IconName::Globe,
                IconMotionKind::Swing(14.0),
                if tunnel_count > 0 { Some(tunnel_count) } else { None },
            ),
            (
                NavTab::McpAudit,
                "MCP 与审计",
                "mcp",
                IconName::Bot,
                IconMotionKind::Swing(16.0),
                if pending_count > 0 { Some(pending_count) } else { None },
            ),
        ];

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

    /// Ctrl+K Global Spotlight Command Palette for instant connection launch
    fn render_command_palette(
        &self,
        p: &ArgusPalette,
        reduced: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let matches = self.command_palette_matches(cx);
        let sel_idx = self.cmd_palette_idx.min(matches.len().saturating_sub(1));

        let card = section_card(p)
            .w(px(560.))
            .p_3()
            .border_color(p.border_strong)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_2()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.cmd_palette_input).small()))
                    .child(
                        div()
                            .font_family("Cascadia Mono")
                            .text_size(px(10.5))
                            .px_1p5()
                            .py_0p5()
                            .rounded(px(4.))
                            .bg(p.layer)
                            .text_color(p.ink_3)
                            .child("ESC"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .max_h(px(360.))
                    .children(if matches.is_empty() {
                        vec![
                            div()
                                .py_6()
                                .text_center()
                                .text_size(px(12.))
                                .text_color(p.ink_3)
                                .child("没有匹配的连接。按 ESC 关闭，或在资产库中新建连接。")
                                .into_any_element(),
                        ]
                    } else {
                        matches
                            .into_iter()
                            .enumerate()
                            .map(|(i, c)| {
                                let is_sel = i == sel_idx;
                                let c_open = c.clone();
                                div()
                                    .id(("cmdp-item", i))
                                    .px_2p5()
                                    .py_2()
                                    .rounded(px(6.))
                                    .cursor_pointer()
                                    .bg(if is_sel { p.accent_soft } else { hsla(0., 0., 0., 0.) })
                                    .hover(|s| s.bg(p.hover_strong))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.cmd_palette_open = false;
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
                                                    .text_color(p.ink)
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
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .child(pill_badge(p, c.env.label(), p.env_color(c.env)))
                                            .child(
                                                div()
                                                    .text_size(px(11.))
                                                    .text_color(if is_sel { p.accent } else { p.ink_3 })
                                                    .child(if c.kind.is_database() {
                                                        "打开库 ↵"
                                                    } else {
                                                        "开终端 ↵"
                                                    }),
                                            ),
                                    )
                                    .into_any_element()
                            })
                            .collect()
                    }),
            )
            .child(
                div()
                    .pt_1p5()
                    .border_t_1()
                    .border_color(p.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(10.5))
                    .text_color(p.ink_3)
                    .child("↑↓ 选择 · Enter 秒开 · Ctrl+Tab 切标签 · Ctrl+W 关闭当前标签")
                    .child(format!("共 {} 条资产", self.connections.len())),
            );

        let animated = if reduced {
            card.into_any_element()
        } else {
            card.with_animation(
                ElementId::NamedInteger("cmdp-card".into(), self.cmd_palette_seq),
                Animation::new(Duration::from_millis(160)).with_easing(ease_out),
                |el, d| el.opacity(d).mt(px(-10.0 * (1.0 - d))),
            )
            .into_any_element()
        };

        div()
            .id("cmdp-scrim")
            .absolute()
            .inset_0()
            .pt(px(84.))
            .bg(hsla(0., 0., 0., 0.42))
            .flex()
            .items_start()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.cmd_palette_open = false;
                    cx.notify();
                }),
            )
            .child(animated)
    }

    /// Argus Fluent Right-Click Context Menu anchored to click position
    fn render_context_menu(
        &self,
        p: &ArgusPalette,
        menu: ContextMenuState,
        reduced: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let vp = window.viewport_size();
        let menu_w = 216.0_f32;
        let est_h = 280.0_f32;
        let x = f32::from(menu.pos.x).min((f32::from(vp.width) - menu_w - 12.0).max(8.0));
        let y = f32::from(menu.pos.y).min((f32::from(vp.height) - est_h - 12.0).max(44.0));

        let mut items: Vec<AnyElement> = Vec::new();
        let mut push_item = |id: &'static str,
                             label: &'static str,
                             shortcut: &'static str,
                             danger: bool,
                             handler: Box<dyn Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>)>| {
            items.push(
                div()
                    .id(id)
                    .px_2p5()
                    .py_1p5()
                    .rounded(px(5.))
                    .cursor_pointer()
                    .hover(move |s| s.bg(if danger { p.danger_soft } else { p.hover_strong }))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .on_click(cx.listener(move |this, ev, window, cx| {
                        this.context_menu = None;
                        handler(this, ev, window, cx);
                    }))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(if danger { p.danger } else { p.ink })
                            .child(label),
                    )
                    .when(!shortcut.is_empty(), |el| {
                        el.child(
                            div()
                                .font_family("Cascadia Mono")
                                .text_size(px(10.5))
                                .text_color(p.ink_3)
                                .child(shortcut),
                        )
                    })
                    .into_any_element(),
            );
        };

        match menu.target {
            ContextMenuTarget::Connection(cid) => {
                if let Some(conn) = self.connections.iter().find(|c| c.id == cid).cloned() {
                    let c1 = conn.clone();
                    push_item(
                        "ctx-conn-open",
                        if conn.kind.is_database() {
                            "打开数据库标签页"
                        } else {
                            "打开 SSH 终端标签页"
                        },
                        "双击",
                        false,
                        Box::new(move |this, _, window, cx| {
                            this.open_connection_primary(&c1, window, cx);
                        }),
                    );
                    if conn.kind == ConnectionKind::Ssh {
                        let al = conn.alias.clone();
                        push_item(
                            "ctx-conn-sftp",
                            "打开 SFTP 文件浏览",
                            "",
                            false,
                            Box::new(move |this, _, window, cx| {
                                this.ssh_open_sftp_tab(al.clone(), window, cx);
                            }),
                        );
                        let c_wt = conn.clone();
                        push_item(
                            "ctx-conn-wt",
                            "在 Windows Terminal 打开",
                            "",
                            false,
                            Box::new(move |this, _, _, cx| {
                                this.launch_external_terminal(&c_wt, cx);
                            }),
                        );
                    }
                    let id_fav = conn.id.clone();
                    push_item(
                        "ctx-conn-fav",
                        if conn.favorite { "取消收藏置顶" } else { "⭐ 收藏置顶" },
                        "",
                        false,
                        Box::new(move |this, _, _, cx| {
                            this.toggle_favorite_conn(&id_fav, cx);
                        }),
                    );
                    let c_test = conn.clone();
                    push_item(
                        "ctx-conn-test",
                        "测试连通与延迟",
                        "",
                        false,
                        Box::new(move |this, _, _, cx| {
                            this.test_connection_async(c_test.clone(), cx);
                        }),
                    );
                    let ep = conn.endpoint_display();
                    push_item(
                        "ctx-conn-copy",
                        "复制连接地址",
                        "",
                        false,
                        Box::new(move |this, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(ep.clone()));
                            this.set_banner("已复制连接地址", false, cx);
                        }),
                    );
                    let c_edit = conn.clone();
                    push_item(
                        "ctx-conn-edit",
                        "编辑配置与凭据",
                        "",
                        false,
                        Box::new(move |this, _, window, cx| {
                            this.open_edit_connection_form(&c_edit, window, cx);
                        }),
                    );
                    let c_del = conn.clone();
                    push_item(
                        "ctx-conn-del",
                        "删除连接",
                        "",
                        true,
                        Box::new(move |this, _, _, cx| {
                            this.request_delete_connection(c_del.clone(), cx);
                        }),
                    );
                }
            }
            ContextMenuTarget::Terminal(tid) => {
                let alias_opt = self
                    .ssh_term_tabs
                    .iter()
                    .find(|t| t.id == tid)
                    .map(|t| t.alias.clone());
                push_item(
                    "ctx-term-copy",
                    "复制选中文本",
                    "Ctrl+Shift+C",
                    false,
                    Box::new(move |this, _, _, cx| {
                        if this.ssh_copy_terminal_selection(tid, cx) {
                            this.set_banner("已复制终端选中文本", false, cx);
                        } else if let Some(t) = this.ssh_term_tabs.iter().find(|t| t.id == tid) {
                            let txt = t.emulator.visible_plain_text();
                            cx.write_to_clipboard(ClipboardItem::new_string(txt));
                            this.set_banner("未选区，已复制当前终端屏幕内容", false, cx);
                        }
                    }),
                );
                push_item(
                    "ctx-term-paste",
                    "粘贴到终端",
                    "Ctrl+Shift+V",
                    false,
                    Box::new(move |this, _, window, cx| {
                        this.ssh_paste_clipboard(tid, window, cx);
                    }),
                );
                push_item(
                    "ctx-term-clear",
                    "清空屏幕",
                    "Ctrl+L",
                    false,
                    Box::new(move |this, _, window, cx| {
                        if let Some(t) = this.ssh_term_tabs.iter_mut().find(|t| t.id == tid) {
                            t.emulator.clear();
                            t.selection = None;
                            t.focus_handle.focus(window, cx);
                        }
                        cx.notify();
                    }),
                );
                push_item(
                    "ctx-term-reconn",
                    "重新连接 SSH",
                    "",
                    false,
                    Box::new(move |this, _, _, cx| {
                        this.ssh_reconnect_terminal_tab(tid, cx);
                    }),
                );
                if let Some(al) = alias_opt {
                    let al_sftp = al.clone();
                    push_item(
                        "ctx-term-sftp",
                        "打开同主机 SFTP",
                        "",
                        false,
                        Box::new(move |this, _, window, cx| {
                            this.ssh_open_sftp_tab(al_sftp.clone(), window, cx);
                        }),
                    );
                    if let Some(prof) = self.connections.iter().find(|c| c.alias == al).cloned() {
                        push_item(
                            "ctx-term-wt",
                            "在 Windows Terminal 打开",
                            "",
                            false,
                            Box::new(move |this, _, _, cx| {
                                this.launch_external_terminal(&prof, cx);
                            }),
                        );
                    }
                }
                push_item(
                    "ctx-term-close",
                    "关闭此终端标签",
                    "Ctrl+W",
                    true,
                    Box::new(move |this, _, _, cx| {
                        this.ssh_close_terminal_tab(tid, cx);
                    }),
                );
            }
            ContextMenuTarget::DbCell { tab_id, row, col } => {
                push_item(
                    "ctx-db-cell",
                    "复制单元格值",
                    "Ctrl+C",
                    false,
                    Box::new(move |this, _, _, cx| {
                        this.db_copy_cell(tab_id, row, col, cx);
                    }),
                );
                push_item(
                    "ctx-db-row-json",
                    "复制整行为 JSON",
                    "",
                    false,
                    Box::new(move |this, _, _, cx| {
                        this.db_copy_row_json(tab_id, row, cx);
                    }),
                );
                push_item(
                    "ctx-db-csv",
                    "导出全部结果为 CSV",
                    "",
                    false,
                    Box::new(move |this, _, _, cx| {
                        this.db_copy_csv(tab_id, cx);
                    }),
                );
            }
        }

        let popup = section_card(p)
            .w(px(menu_w))
            .p_1p5()
            .border_color(p.border_strong)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_0p5()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .children(items);

        let positioned = div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .child(if reduced {
                popup.into_any_element()
            } else {
                popup
                    .with_animation(
                        ElementId::NamedInteger("ctx-menu-in".into(), menu.seq),
                        Animation::new(Duration::from_millis(130)).with_easing(ease_out),
                        |el, d| el.opacity(d).mt(px(-4.0 * (1.0 - d))),
                    )
                    .into_any_element()
            });

        div()
            .id("ctx-menu-scrim")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.close_context_menu(cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    this.close_context_menu(cx);
                }),
            )
            .child(positioned)
    }

    fn render_ssh_pw_prompt_modal(
        &self,
        p: &ArgusPalette,
        reduced: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(prompt) = &self.ssh_pw_prompt else {
            return div().into_any_element();
        };
        let pw_input = prompt.password_input.clone();
        let action_label = if prompt.open_sftp { "连接 SFTP" } else { "连接终端" };
        let remember = prompt.remember_dpapi;

        let card = section_card(p)
            .w(px(400.))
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
                            .child(format!("连接到 {}", prompt.alias)),
                    )
                    .child(
                        Button::new("pw-modal-x")
                            .ghost()
                            .xsmall()
                            .label("✕")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.ssh_pw_prompt = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .font_family("Cascadia Mono")
                    .text_size(px(12.))
                    .text_color(p.ink_2)
                    .child(format!("{}@{}", prompt.username, prompt.endpoint)),
            )
            .child(Input::new(&pw_input).small())
            .child(
                Button::new("pw-remember-toggle")
                    .ghost()
                    .xsmall()
                    .label(if remember {
                        "☑ 记住密码到本机 Windows DPAPI 凭据库（下次直连）"
                    } else {
                        "☐ 仅本次临时连接（不保存密码）"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(pr) = &mut this.ssh_pw_prompt {
                            pr.remember_dpapi = !pr.remember_dpapi;
                        }
                        cx.notify();
                    })),
            )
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
                        Button::new("pw-cancel")
                            .small()
                            .label("取消")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.ssh_pw_prompt = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("pw-submit")
                            .primary()
                            .small()
                            .label(action_label)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.submit_ssh_password_prompt(window, cx);
                            })),
                    ),
            );

        let animated_card = if reduced {
            card.into_any_element()
        } else {
            card.with_animation(
                ElementId::NamedInteger("pw-modal-card".into(), self.ssh_pw_seq),
                Animation::new(Duration::from_millis(200)).with_easing(ease_out),
                |el, d| el.opacity(d).mt(px(14.0 * (1.0 - d))),
            )
            .into_any_element()
        };

        let scrim = div()
            .id("pw-modal-scrim")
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
                    ElementId::NamedInteger("pw-modal-scrim-a".into(), self.ssh_pw_seq),
                    Animation::new(Duration::from_millis(160)).with_easing(ease_out),
                    |el, d| el.opacity(d),
                )
                .into_any_element()
        }
    }

    fn render_delete_confirm_modal(
        &self,
        p: &ArgusPalette,
        target: keystone_vault::ConnectionProfile,
        reduced: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_prod = target.env == keystone_vault::EnvTag::Prod;
        let card = section_card(p)
            .w(px(440.))
            .p_5()
            .border_color(if is_prod { Hsla::from(p.danger) } else { p.border_strong })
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
                            .text_color(p.danger)
                            .child("确认删除连接与凭据"),
                    )
                    .child(pill_badge(p, target.env.label(), p.env_color(target.env))),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(p.ink)
                    .child(format!(
                        "确定要永久删除「{}」（{} · {}）吗？",
                        target.alias,
                        target.kind.display_name(),
                        target.endpoint_display()
                    )),
            )
            .child(
                div()
                    .p_2p5()
                    .rounded(px(6.))
                    .bg(if is_prod { p.danger_soft } else { p.layer })
                    .text_size(px(12.))
                    .text_color(if is_prod { p.danger } else { p.ink_2 })
                    .child(if is_prod {
                        "⚠ 注意：这是一个 PROD（生产）连接。删除后其 DPAPI 加密密码/口令将被清除，且不会影响原 ~/.ssh / ~/.ai-ssh 文件。"
                    } else {
                        "删除后该连接的配置及 DPAPI 加密密码将被永久清除（不会修改你本机原始 ~/.ssh / ~/.ai-ssh 文件）。"
                    }),
            )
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
                        Button::new("del-confirm-cancel")
                            .small()
                            .label("取消")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.confirm_delete = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("del-confirm-ok")
                            .danger()
                            .small()
                            .label("确认删除")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.execute_confirmed_delete(cx);
                            })),
                    ),
            );

        let animated_card = if reduced {
            card.into_any_element()
        } else {
            card.with_animation(
                ElementId::NamedInteger("del-modal-card".into(), self.confirm_delete_seq),
                Animation::new(Duration::from_millis(200)).with_easing(ease_out),
                |el, d| el.opacity(d).mt(px(14.0 * (1.0 - d))),
            )
            .into_any_element()
        };

        let scrim = div()
            .id("del-modal-scrim")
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
                    ElementId::NamedInteger("del-modal-scrim-a".into(), self.confirm_delete_seq),
                    Animation::new(Duration::from_millis(160)).with_easing(ease_out),
                    |el, d| el.opacity(d),
                )
                .into_any_element()
        }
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
        let active_sessions =
            self.ssh_term_tabs.len() + self.db_tabs.len() + self.ssh_sftp_tabs.len();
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
                    .child(format!("资产 {}", self.connections.len()))
                    .child(format!("活跃会话 {active_sessions}"))
                    .child(format!("隧道 {tunnel_count}")),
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
        .flex_none()
        .px_2()
        .py(px(1.5))
        .rounded(px(5.))
        .bg(soft)
        .border_1()
        .border_color(Hsla {
            a: 0.28,
            ..Hsla::from(color)
        })
        .text_size(px(11.))
        .line_height(px(15.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .whitespace_nowrap()
        .child(text.into())
}

pub fn section_card(p: &ArgusPalette) -> Div {
    div()
        .rounded(px(8.))
        .bg(p.card_bg)
        .border_1()
        .border_color(p.border)
}
