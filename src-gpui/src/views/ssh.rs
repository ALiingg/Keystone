use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use keystone_vault::ConnectionKind;

use crate::app::KeystoneApp;
use crate::motion::breathing_dot;
use crate::theme::ArgusPalette;
use crate::views::{pill_badge, section_card};

impl KeystoneApp {
    /// Dedicated SSH Port Forwarding Tunnels page (`NavTab::Tunnels`)
    pub fn render_tunnels_page(
        &self,
        p: &ArgusPalette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let reduced = self.is_reduced_motion(cx);
        let ssh_hosts: Vec<String> = self
            .connections
            .iter()
            .filter(|c| c.kind == ConnectionKind::Ssh)
            .map(|c| c.alias.clone())
            .collect();

        div()
            .size_full()
            .p_5()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_5()
            // Page Header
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
                                    .child("SSH 端口转发隧道"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(p.ink_2)
                                    .child("建立本地端口映射（Local Port Forward），并实时监控数据库自动隧道流量"),
                            ),
                    )
                    .child(
                        Button::new("tun-new-ssh-btn")
                            .small()
                            .label("+ 新建 SSH 跳板机")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_new_connection_form(ConnectionKind::Ssh, window, cx);
                            })),
                    ),
            )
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
                    // SSH bastion picker pills
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .child(div().text_size(px(12.)).text_color(p.ink_2).child("跳板主机："))
                            .children(if ssh_hosts.is_empty() {
                                vec![
                                    div()
                                        .text_size(px(12.))
                                        .text_color(p.ink_3)
                                        .child("暂无 SSH 连接，请先在资产库添加或导入。")
                                        .into_any_element(),
                                ]
                            } else {
                                ssh_hosts
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, alias)| {
                                        let active = self.ssh_tunnel_host_alias.as_deref()
                                            == Some(alias.as_str());
                                        let al_c = alias.clone();
                                        div()
                                            .id(("tun-host-pick", i))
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
                                            .text_size(px(11.5))
                                            .text_color(if active { p.accent } else { p.ink_2 })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.ssh_tunnel_host_alias = Some(al_c.clone());
                                                cx.notify();
                                            }))
                                            .child(alias)
                                            .into_any_element()
                                    })
                                    .collect()
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().flex_1().child(Input::new(&self.tunnel_remote_host).small()))
                            .child(div().w(px(120.)).child(Input::new(&self.tunnel_remote_port).small()))
                            .child(div().w(px(160.)).child(Input::new(&self.tunnel_local_port).small()))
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
            // Active tunnels list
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

    /// Full-bleed SFTP Tab View (`GlobalTab::Sftp(tab_id)`)
    pub fn render_ssh_sftp_tab(
        &self,
        p: &ArgusPalette,
        tab_id: u64,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(tab) = self.ssh_sftp_tabs.iter().find(|t| t.id == tab_id) else {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(p.ink_3)
                .child("SFTP 会话已关闭")
                .into_any_element();
        };

        let path_input = tab.path_input.clone();
        let editor_input = tab.editor_input.clone();

        div()
            .flex_1()
            .min_h_0()
            .p_3()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(pill_badge(p, format!("SFTP · {}", tab.alias), p.warn))
                    .child(div().flex_1().child(Input::new(&path_input).small()))
                    .child(
                        Button::new(("sftp-go", tab_id as usize))
                            .primary()
                            .small()
                            .icon(IconName::RefreshCw)
                            .label(if tab.loading { "加载中..." } else { "浏览目录" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.sftp_refresh_tab(tab_id, cx);
                            })),
                    ),
            )
            .when_some(tab.error.clone(), |el, err| {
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
                            .children(if tab.entries.is_empty() {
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
                                tab.entries
                                    .iter()
                                    .enumerate()
                                    .map(|(i, e)| {
                                        let is_dir = e.is_dir;
                                        let path = e.path.clone();
                                        let p_input = path_input.clone();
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
                                                    p_input.update(cx, |s, cx| {
                                                        s.set_value(path.clone(), window, cx)
                                                    });
                                                    this.sftp_refresh_tab(tab_id, cx);
                                                } else {
                                                    this.sftp_open_file_in_tab(
                                                        tab_id,
                                                        path.clone(),
                                                        window,
                                                        cx,
                                                    );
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
                                                        .text_color(if is_dir {
                                                            p.warn
                                                        } else {
                                                            p.ink_2
                                                        }),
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
                                                tab.selected_file
                                                    .clone()
                                                    .unwrap_or_else(|| "未打开远端文件".into()),
                                            ),
                                    )
                                    .when(tab.selected_file.is_some(), |el| {
                                        el.child(
                                            Button::new(("sftp-save", tab_id as usize))
                                                .primary()
                                                .xsmall()
                                                .label("保存写回远端")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.sftp_save_tab_file(tab_id, cx);
                                                })),
                                        )
                                    }),
                            )
                            .child(div().flex_1().child(Textarea::new(&editor_input).h_full())),
                    ),
            )
            .into_any_element()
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
