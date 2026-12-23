use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::Sizable;
use gpui_kit::*;
use keystone_vault::ThemePreference;

use crate::app::KeystoneApp;
use crate::terminal::find_terminal_theme;
use crate::theme::ArgusPalette;
use crate::views::section_card;

impl KeystoneApp {
    pub fn render_settings(
        &self,
        p: &ArgusPalette,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let themes = [
            (ThemePreference::System, "跟随 Windows 系统"),
            (ThemePreference::Light, "浅色 (Argus Light)"),
            (ThemePreference::Dark, "深色 (Argus Dark)"),
        ];
        let active_tt = find_terminal_theme(&self.settings.terminal_theme);

        div()
            .size_full()
            .p_5()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_5()
            .max_w(px(780.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(24.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("设置"),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.ink_2)
                            .child("外观主题、终端交互偏好、MCP 截断与安全守卫参数"),
                    ),
            )
            // Appearance & Terminal Preferences Card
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
                            .child("外观与终端体验"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .children(themes.iter().enumerate().map(|(i, (pref, lbl))| {
                                let active = self.settings.theme_mode == *pref;
                                let pv = *pref;
                                div()
                                    .id(("set-theme", i))
                                    .px_3()
                                    .py_1p5()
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
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.apply_theme_pref(pv, window, cx);
                                    }))
                                    .child(*lbl)
                            })),
                    )
                    .child(
                        div()
                            .pt_2()
                            .border_t_1()
                            .border_color(p.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("界面动效 (Argus Fluent Motion)"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p.ink_3)
                                            .child("导航指示条滑移、侧栏/详情抽屉展开、页面切入、弹窗浮升与图标微动效"),
                                    ),
                            )
                            .child(
                                Button::new("set-motion-toggle")
                                    .small()
                                    .label(if self.settings.reduce_motion {
                                        "当前：减弱动效（点击开启）"
                                    } else {
                                        "当前：完整 Argus 动效（点击减弱）"
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.settings.reduce_motion = !this.settings.reduce_motion;
                                        let _ = this.vault.save_settings(&this.settings);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .pt_2()
                            .border_t_1()
                            .border_color(p.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("终端选中文本自动复制 (Copy on Select)"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(p.ink_3)
                                            .child(format!(
                                                "当前默认终端主题：{} · 字号 {}px（可在终端右侧抽屉随时切换并持久化）",
                                                active_tt.name,
                                                self.settings.terminal_font_size as u32
                                            )),
                                    ),
                            )
                            .child(
                                Button::new("set-copy-on-sel")
                                    .small()
                                    .label(if self.settings.copy_on_select {
                                        "☑ 已开启选中即复制"
                                    } else {
                                        "☐ 已关闭选中即复制"
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.settings.copy_on_select =
                                            !this.settings.copy_on_select;
                                        let _ = this.vault.save_settings(&this.settings);
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            // MCP & Runtime Guardrails Card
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
                            .child("MCP 安全与 Token 截断参数"),
                    )
                    .child(setting_row(
                        p,
                        "MCP 最大返回行数",
                        "防止 SELECT 大表撑爆 AI 上下文（默认 100）",
                        Input::new(&self.set_max_rows).small(),
                    ))
                    .child(setting_row(
                        p,
                        "MCP 最大文本字节",
                        "SSH 输出与 SFTP 读取单次上限（默认 32768）",
                        Input::new(&self.set_max_bytes).small(),
                    ))
                    .child(setting_row(
                        p,
                        "查询/命令超时（秒）",
                        "数据库查询与 SSH 执行超时（默认 30）",
                        Input::new(&self.set_timeout_secs).small(),
                    ))
                    .child(setting_row(
                        p,
                        "外部终端程序",
                        "点击「WT / Windows Terminal」时调用的可执行文件",
                        Input::new(&self.set_ext_terminal).small(),
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .pt_1()
                            .child(
                                Button::new("set-autolaunch-toggle")
                                    .ghost()
                                    .small()
                                    .label(if self.settings.auto_launch_approval_ui {
                                        "☑ 收到 MCP 审批请求时若桌面端未运行则自动拉起审批窗口"
                                    } else {
                                        "☐ 收到 MCP 审批请求时若桌面端未运行则自动拉起（关闭则直接安全拒绝）"
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.settings.auto_launch_approval_ui =
                                            !this.settings.auto_launch_approval_ui;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("set-save-btn")
                                    .primary()
                                    .small()
                                    .label("保存设置")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_settings_from_inputs(cx);
                                    })),
                            ),
                    ),
            )
            // Vault path info
            .child(
                section_card(p)
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(14.))
                            .child("安全存储信息"),
                    )
                    .child(
                        div()
                            .font_family("Cascadia Mono")
                            .text_size(px(12.))
                            .text_color(p.ink_2)
                            .child(format!("凭据库路径：{}", self.vault.db_path().display())),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.ink_3)
                            .child("所有密码与私钥口令均由 Windows DPAPI (CurrentUser) 加密后写入 SQLite，不以明文落盘，且绝不通过 MCP 协议返回给 AI。"),
                    ),
            )
    }
}

fn setting_row(
    p: &ArgusPalette,
    title: &'static str,
    desc: &'static str,
    control: impl IntoElement,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(div().font_weight(FontWeight::MEDIUM).child(title))
                .child(div().text_size(px(11.)).text_color(p.ink_3).child(desc)),
        )
        .child(div().w(px(220.)).child(control))
}
