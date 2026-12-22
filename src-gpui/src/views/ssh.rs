use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use keystone_vault::ConnectionKind;

use crate::app::{KeystoneApp, SshSubTab};
use crate::motion::{breathing_dot, ease_enter, progress_sweep_bar};
use crate::theme::ArgusPalette;
use crate::views::{pill_badge, section_card};

impl KeystoneApp {
    pub fn render_ssh(
        &self,
        p: &ArgusPalette,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let reduced = self.is_reduced_motion(cx);
        let ssh_conns: Vec<_> = self
            .connections
            .iter()
            .filter(|c| c.kind == ConnectionKind::Ssh)
            .cloned()
            .collect();

        let active_ssh = self
            .ssh_selected_alias
            .as_deref()
            .and_then(|a| self.connections.iter().find(|c| c.alias == a))
            .cloned();

        let sub_tabs = [
            (SshSubTab::Terminal, "交互终端"),
            (SshSubTab::Sftp, "SFTP 文件"),
            (SshSubTab::Tunnels, "端口转发隧道"),
        ];

        div()
            .size_full()
            .flex()
            .flex_row()
            .min_h_0()
            // Left 236px SSH Host Rail
            .child(
                div()
                    .w(px(236.))
                    .h_full()
                    .flex_shrink_0()
                    .bg(p.surface_subtle)
                    .border_r_1()
                    .border_color(p.border)
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .p_3()
                            .border_b_1()
                            .border_color(p.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(12.))
                                    .child("SSH 主机"),
                            )
                            .child(
                                Button::new("ssh-add-btn")
                                    .ghost()
                                    .xsmall()
                                    .label("+ 新建")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_new_connection_form(
                                            ConnectionKind::Ssh,
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .overflow_y_scrollbar()
                            .p_1p5()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(if ssh_conns.is_empty() {
                                vec![
                                    div()
                                        .p_4()
                                        .text_center()
                                        .text_size(px(11.))
                                        .text_color(p.ink_3)
                                        .child("暂无 SSH 主机，可导入本机配置或新建。")
                                        .into_any_element(),
                                ]
                            } else {
                                ssh_conns
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, c)| {
                                        let active = self.ssh_selected_alias.as_deref()
                                            == Some(&c.alias);
                                        let connected = self.term_connected_alias.as_deref()
                                            == Some(&c.alias);
                                        let alias = c.alias.clone();
                                        div()
                                            .id(("ssh-host", i))
                                            .px_2p5()
                                            .py_2()
                                            .rounded(px(6.))
                                            .cursor_pointer()
                                            .bg(if active { p.accent_soft } else { hsla(0., 0., 0., 0.) })
                                            .hover(|s| s.bg(p.hover))
                                            .flex()
                                            .flex_col()
                                            .gap_0p5()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.ssh_selected_alias = Some(alias.clone());
                                                cx.notify();
                                            }))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(if active { p.accent } else { p.ink })
                                                            .truncate()
                                                            .child(c.alias.clone()),
                                                    )
                                                    .when(connected, |el| {
                                                        el.child(
                                                            div()
                                                                .flex()
                                                                .items_center()
                                                                .gap_1()
                                                                .child(breathing_dot(
                                                                    ("ssh-dot", i),
                                                                    p.success,
                                                                    !reduced,
                                                                ))
                                                                .child(pill_badge(
                                                                    p,
                                                                    "在线",
                                                                    p.success,
                                                                )),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .font_family("Cascadia Mono")
                                                    .text_size(px(11.))
                                                    .text_color(p.ink_3)
                                                    .truncate()
                                                    .child(format!("{}@{}", c.username, c.endpoint_display())),
                                            )
                                            .into_any_element()
                                    })
                                    .collect()
                            }),
                    ),
            )
            // Right Main SSH Workspace
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    // 48px Sub-tab toolbar
                    .child(
                        div()
                            .h(px(48.))
                            .px_4()
                            .border_b_1()
                            .border_color(p.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .children(sub_tabs.iter().enumerate().map(|(i, (st, lbl))| {
                                        let active = self.ssh_sub_tab == *st;
                                        let st_v = *st;
                                        div()
                                            .id(("ssh-sub", i))
                                            .px_3()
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
                                                if this.ssh_sub_tab != st_v {
                                                    this.ssh_sub_tab = st_v;
                                                    this.ssh_sub_seq = this.ssh_sub_seq.wrapping_add(1);
                                                    cx.notify();
                                                }
                                            }))
                                            .child(*lbl)
                                    })),
                            )
                            .when_some(active_ssh.clone(), |el, prof| {
                                let prof_wt = prof.clone();
                                el.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            Button::new("ssh-ext-wt")
                                                .ghost()
                                                .small()
                                                .icon(IconName::ExternalLink)
                                                .label("Windows Terminal 打开")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.launch_external_terminal(&prof_wt, cx);
                                                })),
                                        ),
                                )
                            }),
                    )
                    // Fluent progress sweep bar when connecting terminal or loading SFTP
                    .when(self.term_connecting || self.sftp_loading, |el| {
                        el.child(progress_sweep_bar("ssh-busy-sweep", p.accent))
                    })
                    // Sub-view body with Argus entrance glide
                    .child({
                        let sub_el = match self.ssh_sub_tab {
                            SshSubTab::Terminal => self.render_ssh_terminal(p, cx).into_any_element(),
                            SshSubTab::Sftp => self.render_ssh_sftp(p, cx).into_any_element(),
                            SshSubTab::Tunnels => self.render_ssh_tunnels(p, reduced, cx).into_any_element(),
                        };
                        let wrap = div().flex_1().min_h_0().flex().flex_col().child(sub_el);
                        if reduced {
                            wrap.into_any_element()
                        } else {
                            wrap.with_animation(
                                ElementId::NamedInteger("ssh-sub-in".into(), self.ssh_sub_seq),
                                Animation::new(Duration::from_millis(190)).with_easing(ease_enter),
                                |el, d| el.opacity(0.3 + 0.7 * d).mt(px(8.0 * (1.0 - d))),
                            )
                            .into_any_element()
                        }
                    }),
            )
    }

    fn render_ssh_terminal(
        &self,
        p: &ArgusPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let lines = self.term_screen.render_lines(220);
        let connected = self.term_session.is_some();

        div()
            .flex_1()
            .min_h_0()
            .p_3()
            .flex()
            .flex_col()
            .gap_2p5()
            // Controls bar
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
                                Button::new("term-connect-btn")
                                    .primary()
                                    .small()
                                    .label(if self.term_connecting {
                                        "连接中..."
                                    } else if connected {
                                        "重新连接"
                                    } else {
                                        "连接终端"
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.ssh_connect_terminal(cx);
                                    })),
                            )
                            .when(connected, |el| {
                                el.child(
                                    Button::new("term-ctrlc-btn")
                                        .ghost()
                                        .small()
                                        .label("发送 Ctrl+C")
                                        .on_click(cx.listener(|this, _, _, _| {
                                            if let Some(s) = &this.term_session {
                                                s.send_bytes(vec![0x03]);
                                            }
                                        })),
                                )
                                .child(
                                    Button::new("term-disc-btn")
                                        .danger()
                                        .small()
                                        .label("断开")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(s) = this.term_session.take() {
                                                s.close();
                                            }
                                            this.term_connected_alias = None;
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    .child(
                        Button::new("term-clear-btn")
                            .ghost()
                            .xsmall()
                            .label("清屏")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.term_screen.clear();
                                cx.notify();
                            })),
                    ),
            )
            // Monospace terminal canvas
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .p_3()
                    .rounded(px(8.))
                    .bg(p.term_bg)
                    .border_1()
                    .border_color(p.border_strong)
                    .overflow_y_scrollbar()
                    .font_family("Cascadia Mono")
                    .text_size(px(12.))
                    .text_color(p.term_fg)
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .children(lines.into_iter().map(|line| {
                        div()
                            .min_h(px(16.))
                            .child(if line.is_empty() { " ".to_string() } else { line })
                    })),
            )
            // Command input line
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.term_cmd_input).small()))
                    .child(
                        Button::new("term-send-btn")
                            .primary()
                            .small()
                            .label("发送命令")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.ssh_send_terminal_line(window, cx);
                            })),
                    ),
            )
    }

    fn render_ssh_sftp(&self, p: &ArgusPalette, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex_1()
            .min_h_0()
            .p_3()
            .flex()
            .flex_col()
            .gap_3()
            // Path toolbar
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.sftp_path_input).small()))
                    .child(
                        Button::new("sftp-go-btn")
                            .primary()
                            .small()
                            .icon(IconName::RefreshCw)
                            .label(if self.sftp_loading { "加载中..." } else { "浏览目录" })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sftp_refresh(cx);
                            })),
                    ),
            )
            .when_some(self.sftp_error.clone(), |el, err| {
                el.child(
                    div()
                        .px_3()
                        .py_1p5()
                        .rounded(px(6.))
                        .bg(p.danger_soft)
                        .text_size(px(12.))
                        .text_color(p.danger)
                        .child(err),
                )
            })
            // Split: directory listing + file editor/preview
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .gap_3()
                    .child(
                        section_card(p)
                            .w(px(340.))
                            .h_full()
                            .overflow_y_scrollbar()
                            .p_1p5()
                            .children(if self.sftp_entries.is_empty() {
                                vec![
                                    div()
                                        .p_6()
                                        .text_center()
                                        .text_size(px(12.))
                                        .text_color(p.ink_3)
                                        .child("点击「浏览目录」加载远端文件列表")
                                        .into_any_element(),
                                ]
                            } else {
                                self.sftp_entries
                                    .iter()
                                    .enumerate()
                                    .map(|(i, e)| {
                                        let is_dir = e.is_dir;
                                        let path = e.path.clone();
                                        let size_str = if is_dir {
                                            "DIR".into()
                                        } else {
                                            format_bytes(e.size)
                                        };
                                        div()
                                            .id(("sftp-ent", i))
                                            .px_2p5()
                                            .py_1p5()
                                            .rounded(px(5.))
                                            .hover(|s| s.bg(p.hover))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                if is_dir {
                                                    this.sftp_path_input.update(cx, |s, cx| {
                                                        s.set_value(path.clone(), window, cx)
                                                    });
                                                    this.sftp_refresh(cx);
                                                } else {
                                                    this.sftp_open_file(path.clone(), window, cx);
                                                }
                                            }))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(
                                                        Icon::new(if is_dir {
                                                            IconName::Folder
                                                        } else {
                                                            IconName::FolderOpen
                                                        })
                                                        .size(px(13.))
                                                        .text_color(if is_dir { p.warn } else { p.ink_2 }),
                                                    )
                                                    .child(
                                                        div()
                                                            .font_family("Cascadia Mono")
                                                            .text_size(px(12.))
                                                            .truncate()
                                                            .child(e.name.clone()),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .font_family("Cascadia Mono")
                                                    .text_size(px(10.))
                                                    .text_color(p.ink_3)
                                                    .child(size_str),
                                            )
                                            .into_any_element()
                                    })
                                    .collect()
                            }),
                    )
                    .child(
                        section_card(p)
                            .flex_1()
                            .h_full()
                            .p_3()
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
                                            .font_family("Cascadia Mono")
                                            .text_size(px(12.))
                                            .text_color(p.ink_2)
                                            .child(
                                                self.sftp_selected_file
                                                    .clone()
                                                    .unwrap_or_else(|| "未打开远端文件".into()),
                                            ),
                                    )
                                    .when(self.sftp_selected_file.is_some(), |el| {
                                        el.child(
                                            Button::new("sftp-save-btn")
                                                .primary()
                                                .xsmall()
                                                .label("保存写回远端")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.sftp_save_current_file(cx);
                                                })),
                                        )
                                    }),
                            )
                            .child(div().flex_1().child(Textarea::new(&self.sftp_editor_input).h_full())),
                    ),
            )
    }

    fn render_ssh_tunnels(
        &self,
        p: &ArgusPalette,
        reduced: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .flex_1()
            .min_h_0()
            .p_4()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_4()
            // Quick Create Tunnel Card
            .child(
                section_card(p)
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(14.))
                            .child("新建本地端口转发隧道 (Local Port Forward)"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().child(Input::new(&self.tunnel_remote_host).small()))
                            .child(div().w(px(120.)).child(Input::new(&self.tunnel_remote_port).small()))
                            .child(div().w(px(150.)).child(Input::new(&self.tunnel_local_port).small()))
                            .child(
                                Button::new("tun-start-btn")
                                    .primary()
                                    .small()
                                    .label("建立隧道")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.start_manual_tunnel(cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.ink_3)
                            .child("提示：数据库配置了「SSH 隧道/跳板」字段后，连接查询时会自动复用或创建临时隧道并显示在下方。"),
                    ),
            )
            // Active tunnels table
            .child(
                section_card(p)
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(14.))
                            .child(format!("活跃隧道 ({})", self.active_tunnels.len())),
                    )
                    .children(if self.active_tunnels.is_empty() {
                        vec![
                            div()
                                .py_6()
                                .text_center()
                                .text_color(p.ink_3)
                                .child("当前没有正在运行的 SSH 端口转发隧道。")
                                .into_any_element(),
                        ]
                    } else {
                        self.active_tunnels
                            .iter()
                            .enumerate()
                            .map(|(i, t)| {
                                let tid = t.id.clone();
                                div()
                                    .id(("tun-row", i))
                                    .px_3()
                                    .py_2()
                                    .rounded(px(6.))
                                    .bg(p.layer)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_3()
                                            .child(breathing_dot(
                                                ("tun-live-dot", i),
                                                p.success,
                                                !reduced,
                                            ))
                                            .child(pill_badge(p, t.ssh_alias.clone(), p.success))
                                            .child(
                                                div()
                                                    .font_family("Cascadia Mono")
                                                    .text_size(px(12.))
                                                    .child(format!(
                                                        "{} → {}:{}",
                                                        t.local_addr, t.remote_host, t.remote_port
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .font_family("Cascadia Mono")
                                                    .text_size(px(11.))
                                                    .text_color(p.ink_3)
                                                    .child(format!(
                                                        "连接 {} · ↓{} ↑{}",
                                                        t.active_conns,
                                                        format_bytes(t.bytes_in),
                                                        format_bytes(t.bytes_out)
                                                    )),
                                            ),
                                    )
                                    .child(
                                        Button::new(("tun-stop", i))
                                            .danger()
                                            .xsmall()
                                            .label("关闭")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.stop_tunnel(tid.clone(), cx);
                                            })),
                                    )
                                    .into_any_element()
                            })
                            .collect()
                    }),
            )
    }
}

fn format_bytes(b: u64) -> String {
    if b < 1024 {
        format!("{b} B")
    } else if b < 1024 * 1024 {
        format!("{:.1} KB", b as f64 / 1024.0)
    } else {
        format!("{:.1} MB", b as f64 / (1024.0 * 1024.0))
    }
}
