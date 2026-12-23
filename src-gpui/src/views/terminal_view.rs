use std::time::Instant;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::Sizable;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::{ContextMenuTarget, KeystoneApp};
use crate::motion::{animate_f32, breathing_dot, ease_move, ease_out, progress_sweep_bar};
use crate::terminal::{TERMINAL_THEMES, TerminalSelection, encode_key_event, find_terminal_theme};
use crate::theme::ArgusPalette;

const TERM_PAD_X: f32 = 12.0;
const TERM_PAD_Y: f32 = 8.0;

impl KeystoneApp {
    /// Termius-grade full-bleed real interactive VT100/xterm-256color terminal view:
    /// - Single-pass `StyledText` row rendering (1 GPUI text element per row, crisp CJK + monospace)
    /// - Mouse drag selection, double-click word/IP/path select, triple-click line select + copy-on-select
    /// - Right-click Argus Fluent context menu (Copy / Paste / Clear / Reconnect / SFTP / WT)
    /// - Harmonized themed sub-toolbar matching active terminal theme chrome
    /// - Instant 0ms PTY streaming, dynamic PTY resize, bracketed paste, persisted theme & font size
    pub fn render_fullbleed_terminal(
        &self,
        p: &ArgusPalette,
        tab_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let reduced = self.is_reduced_motion(cx);
        let Some(tab) = self.ssh_term_tabs.iter().find(|t| t.id == tab_id) else {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(p.ink_3)
                .child("终端会话已关闭")
                .into_any_element();
        };

        let term_theme = find_terminal_theme(&self.settings.terminal_theme);
        let term_bg = rgb(term_theme.bg);
        let term_fg = rgb(term_theme.fg);
        let bar_bg = rgb(term_theme.chrome_bg);
        let bar_border = Hsla::from(rgb(term_theme.chrome_border));
        let bar_ink_dim = if term_theme.is_light {
            rgb(0x5b5f6d)
        } else {
            rgb(0x8ea0b5)
        };

        let font_px = self.settings.terminal_font_size;
        let line_h_px = (font_px * 1.44).round();
        // Cascadia Mono character advance ratio
        let char_w_px = font_px * 0.602;

        let focus_handle = tab.focus_handle.clone();
        let is_focused = focus_handle.is_focused(window);
        let connected = tab.session.is_some();
        let connecting = tab.connecting;
        let alias = tab.alias.clone();
        let cols = tab.emulator.cols;
        let rows = tab.emulator.rows;
        let scrollback = tab.emulator.scrollback_offset;
        let has_selection = tab.selection.is_some_and(|s| !s.is_empty());

        let styled_rows = tab.emulator.render_styled_rows(
            term_theme,
            tab.selection,
            is_focused,
            self.cursor_blink_on || reduced,
        );

        let profile_opt = self.connections.iter().find(|c| c.alias == alias).cloned();
        let last_measured = tab.last_size_px.clone();
        let origin_cell = tab.canvas_origin.clone();
        let origin_down = tab.canvas_origin.clone();
        let origin_move = tab.canvas_origin.clone();

        // Smoothly animated collapsible Termius-style right Theme & Font drawer
        let drawer_w = animate_f32(
            "term-theme-drawer-w",
            if self.term_drawer_open { 248.0 } else { 0.0 },
            220,
            ease_move,
            reduced,
            window,
            cx,
        );
        let drawer_op = animate_f32(
            "term-theme-drawer-op",
            if self.term_drawer_open { 1.0 } else { 0.0 },
            170,
            ease_out,
            reduced,
            window,
            cx,
        );

        let entity_handle = cx.entity().downgrade();
        let focus_for_click = focus_handle.clone();

        div()
            .id(("full-term-root", tab_id as usize))
            .size_full()
            .flex()
            .flex_col()
            .bg(term_bg)
            // Seamless themed sub-toolbar (harmonized with terminal theme chrome!)
            .child(
                div()
                    .h(px(34.))
                    .px_3()
                    .bg(bar_bg)
                    .border_b_1()
                    .border_color(bar_border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .child(breathing_dot(
                                ("fterm-dot", tab_id as usize),
                                if connected {
                                    p.success
                                } else if connecting {
                                    p.warn
                                } else {
                                    p.danger
                                },
                                connected && !reduced,
                            ))
                            .child(
                                div()
                                    .font_family("Cascadia Mono")
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(term_fg)
                                    .child(alias.clone()),
                            )
                            .when_some(profile_opt.clone(), |el, prof| {
                                el.child(
                                    div()
                                        .font_family("Cascadia Mono")
                                        .text_size(px(11.))
                                        .text_color(bar_ink_dim)
                                        .child(format!(
                                            "{}@{}",
                                            prof.username,
                                            prof.endpoint_display()
                                        )),
                                )
                            })
                            .child(
                                div()
                                    .font_family("Cascadia Mono")
                                    .text_size(px(10.5))
                                    .text_color(bar_ink_dim)
                                    .child(format!("{cols}×{rows}")),
                            )
                            .when(scrollback > 0, |el| {
                                el.child(
                                    div()
                                        .id(("term-scroll-pill", tab_id as usize))
                                        .px_1p5()
                                        .py(px(1.))
                                        .rounded(px(4.))
                                        .bg(p.warn_soft)
                                        .text_size(px(10.5))
                                        .text_color(p.warn)
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(t) = this
                                                .ssh_term_tabs
                                                .iter_mut()
                                                .find(|t| t.id == tab_id)
                                            {
                                                t.emulator.reset_scroll();
                                            }
                                            cx.notify();
                                        }))
                                        .child(format!("回看 +{scrollback} 行（点击回到底部）")),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(term_bar_btn(
                                ("fterm-copy", tab_id as usize),
                                if has_selection { "复制选区" } else { "复制屏显" },
                                term_fg,
                                bar_border,
                                cx.listener(move |this, _, _, cx| {
                                    if this.ssh_copy_terminal_selection(tab_id, cx) {
                                        this.set_banner("已复制终端选中文本", false, cx);
                                    } else if let Some(t) =
                                        this.ssh_term_tabs.iter().find(|t| t.id == tab_id)
                                    {
                                        let txt = t.emulator.visible_plain_text();
                                        cx.write_to_clipboard(ClipboardItem::new_string(txt));
                                        this.set_banner("已复制当前终端屏幕内容", false, cx);
                                    }
                                }),
                            ))
                            .child(term_bar_btn(
                                ("fterm-paste", tab_id as usize),
                                "粘贴",
                                term_fg,
                                bar_border,
                                cx.listener(move |this, _, window, cx| {
                                    this.ssh_paste_clipboard(tab_id, window, cx);
                                }),
                            ))
                            .child(term_bar_btn(
                                ("fterm-sftp", tab_id as usize),
                                "SFTP",
                                term_fg,
                                bar_border,
                                cx.listener({
                                    let al = alias.clone();
                                    move |this, _, window, cx| {
                                        this.ssh_open_sftp_tab(al.clone(), window, cx);
                                    }
                                }),
                            ))
                            .when(!connected, |el| {
                                el.child(
                                    Button::new(("fterm-reconn", tab_id as usize))
                                        .primary()
                                        .xsmall()
                                        .label(if connecting { "连接中..." } else { "重连" })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.ssh_reconnect_terminal_tab(tab_id, cx);
                                        })),
                                )
                            })
                            .when_some(profile_opt, |el, prof| {
                                el.child(term_bar_btn(
                                    ("fterm-wt", tab_id as usize),
                                    "WT",
                                    term_fg,
                                    bar_border,
                                    cx.listener(move |this, _, _, cx| {
                                        this.launch_external_terminal(&prof, cx);
                                    }),
                                ))
                            })
                            .child(term_bar_btn(
                                ("fterm-clear", tab_id as usize),
                                "清屏",
                                term_fg,
                                bar_border,
                                cx.listener(move |this, _, window, cx| {
                                    if let Some(t) =
                                        this.ssh_term_tabs.iter_mut().find(|t| t.id == tab_id)
                                    {
                                        t.emulator.clear();
                                        t.selection = None;
                                        t.focus_handle.focus(window, cx);
                                    }
                                    cx.notify();
                                }),
                            ))
                            .child(term_bar_btn(
                                ("fterm-themes", tab_id as usize),
                                "配色 / 字体",
                                if self.term_drawer_open {
                                    p.accent
                                } else {
                                    term_fg
                                },
                                bar_border,
                                cx.listener(|this, _, _, cx| {
                                    this.term_drawer_open = !this.term_drawer_open;
                                    cx.notify();
                                }),
                            )),
                    ),
            )
            .when(connecting, |el| {
                el.child(progress_sweep_bar("fterm-sweep", p.accent))
            })
            // Main Body: Full-Bleed StyledText Terminal Canvas + Collapsible Theme Drawer
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_row()
                    .child(
                        div()
                            .id(("term-canvas-vp", tab_id as usize))
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .bg(term_bg)
                            .text_color(term_fg)
                            .px(px(TERM_PAD_X))
                            .py(px(TERM_PAD_Y))
                            .overflow_hidden()
                            .cursor_text()
                            .track_focus(&focus_handle)
                            // Mouse Down Left: Focus + Click / Double-click Word / Triple-click Line / Drag Selection
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                    this.close_context_menu(cx);
                                    focus_for_click.focus(window, cx);
                                    let (ox, oy) = origin_down.get();
                                    let (r, c) = pos_to_cell(
                                        ev.position,
                                        ox,
                                        oy,
                                        char_w_px,
                                        line_h_px,
                                        rows,
                                        cols,
                                    );
                                    let mut auto_copied = false;
                                    if let Some(t) =
                                        this.ssh_term_tabs.iter_mut().find(|t| t.id == tab_id)
                                    {
                                        if ev.click_count >= 3 {
                                            t.selection = Some(TerminalSelection {
                                                anchor: (r, 0),
                                                head: (r, t.emulator.cols.saturating_sub(1)),
                                                dragging: false,
                                            });
                                            auto_copied = this.settings.copy_on_select;
                                        } else if ev.click_count == 2 {
                                            let (s, e) = t.emulator.word_bounds_at(r, c);
                                            t.selection = Some(TerminalSelection {
                                                anchor: s,
                                                head: e,
                                                dragging: false,
                                            });
                                            auto_copied = this.settings.copy_on_select;
                                        } else {
                                            t.selection = Some(TerminalSelection {
                                                anchor: (r, c),
                                                head: (r, c),
                                                dragging: true,
                                            });
                                        }
                                    }
                                    if auto_copied {
                                        this.ssh_copy_terminal_selection(tab_id, cx);
                                    }
                                    cx.notify();
                                }),
                            )
                            // Mouse Move: Extend active drag selection
                            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                                let is_dragging = this
                                    .ssh_term_tabs
                                    .iter()
                                    .find(|t| t.id == tab_id)
                                    .and_then(|t| t.selection)
                                    .is_some_and(|s| s.dragging);
                                if !is_dragging {
                                    return;
                                }
                                let (ox, oy) = origin_move.get();
                                let (r, c) = pos_to_cell(
                                    ev.position,
                                    ox,
                                    oy,
                                    char_w_px,
                                    line_h_px,
                                    rows,
                                    cols,
                                );
                                if let Some(t) =
                                    this.ssh_term_tabs.iter_mut().find(|t| t.id == tab_id)
                                {
                                    if let Some(sel) = &mut t.selection {
                                        if sel.head != (r, c) {
                                            sel.head = (r, c);
                                            cx.notify();
                                        }
                                    }
                                }
                            }))
                            // Mouse Up Left: Finalize drag selection & optional copy-on-select
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    let mut should_copy = false;
                                    if let Some(t) =
                                        this.ssh_term_tabs.iter_mut().find(|t| t.id == tab_id)
                                    {
                                        if let Some(sel) = &mut t.selection {
                                            if sel.dragging {
                                                sel.dragging = false;
                                                if sel.is_empty() {
                                                    t.selection = None;
                                                } else if this.settings.copy_on_select {
                                                    should_copy = true;
                                                }
                                                cx.notify();
                                            }
                                        }
                                    }
                                    if should_copy {
                                        this.ssh_copy_terminal_selection(tab_id, cx);
                                    }
                                }),
                            )
                            // Mouse Down Right: Argus Fluent Terminal Context Menu
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                    this.open_context_menu(
                                        ev.position,
                                        ContextMenuTarget::Terminal(tab_id),
                                        cx,
                                    );
                                }),
                            )
                            // Mouse Wheel Scrollback
                            .on_scroll(cx.listener(move |this, ev: &ScrollEvent, _, cx| {
                                let delta_y = match ev.delta {
                                    ScrollDelta::Lines(pt) => pt.y.round() as isize * 3,
                                    ScrollDelta::Pixels(pt) => {
                                        (f32::from(pt.y) / 18.0).round() as isize
                                    }
                                };
                                if delta_y != 0 {
                                    if let Some(t) =
                                        this.ssh_term_tabs.iter_mut().find(|t| t.id == tab_id)
                                    {
                                        t.emulator.scroll_lines(delta_y);
                                    }
                                    cx.notify();
                                }
                            }))
                            // Keyboard Input -> xterm-256color PTY bytes
                            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                                let ks = &ev.keystroke;
                                // Let global tab switching & command palette shortcuts bubble to root!
                                if ks.modifiers.control
                                    && (ks.key == "tab"
                                        || (!ks.modifiers.shift
                                            && ks.key.len() == 1
                                            && ks.key.as_bytes()[0].is_ascii_digit()))
                                {
                                    return;
                                }
                                // Ctrl+Shift+V -> Bracketed Paste
                                if ks.modifiers.control
                                    && ks.modifiers.shift
                                    && ks.key.eq_ignore_ascii_case("v")
                                {
                                    this.ssh_paste_clipboard(tab_id, window, cx);
                                    cx.stop_propagation();
                                    return;
                                }
                                // Ctrl+Shift+C -> Copy Selection (or visible screen)
                                if ks.modifiers.control
                                    && ks.modifiers.shift
                                    && ks.key.eq_ignore_ascii_case("c")
                                {
                                    if this.ssh_copy_terminal_selection(tab_id, cx) {
                                        this.set_banner("已复制终端选中文本", false, cx);
                                    } else if let Some(t) =
                                        this.ssh_term_tabs.iter().find(|t| t.id == tab_id)
                                    {
                                        let txt = t.emulator.visible_plain_text();
                                        cx.write_to_clipboard(ClipboardItem::new_string(txt));
                                        this.set_banner("已复制终端屏幕内容", false, cx);
                                    }
                                    cx.stop_propagation();
                                    return;
                                }
                                // Shift+PageUp / PageDown -> local scrollback
                                if ks.modifiers.shift && ks.key == "pageup" {
                                    if let Some(t) =
                                        this.ssh_term_tabs.iter_mut().find(|t| t.id == tab_id)
                                    {
                                        t.emulator.scroll_lines(12);
                                    }
                                    cx.notify();
                                    cx.stop_propagation();
                                    return;
                                }
                                if ks.modifiers.shift && ks.key == "pagedown" {
                                    if let Some(t) =
                                        this.ssh_term_tabs.iter_mut().find(|t| t.id == tab_id)
                                    {
                                        t.emulator.scroll_lines(-12);
                                    }
                                    cx.notify();
                                    cx.stop_propagation();
                                    return;
                                }

                                let app_cursor = this
                                    .ssh_term_tabs
                                    .iter()
                                    .find(|t| t.id == tab_id)
                                    .map(|t| t.emulator.application_cursor())
                                    .unwrap_or(false);

                                if let Some(bytes) = encode_key_event(ev, app_cursor) {
                                    if let Some(t) =
                                        this.ssh_term_tabs.iter_mut().find(|t| t.id == tab_id)
                                    {
                                        t.selection = None;
                                        t.emulator.reset_scroll();
                                        t.last_activity = Instant::now();
                                        this.cursor_blink_on = true;
                                        if let Some(sess) = &t.session {
                                            sess.send_bytes(bytes);
                                        }
                                    }
                                    cx.stop_propagation();
                                }
                            }))
                            // Bounds observer: tracks canvas origin (for mouse selection) + dynamic PTY resize
                            .child(
                                canvas(
                                    move |bounds, window, cx| {
                                        origin_cell.set((
                                            f32::from(bounds.origin.x),
                                            f32::from(bounds.origin.y),
                                        ));
                                        let avail_w = (f32::from(bounds.size.width)
                                            - TERM_PAD_X * 2.0)
                                            .max(160.0);
                                        let avail_h = (f32::from(bounds.size.height)
                                            - TERM_PAD_Y * 2.0)
                                            .max(100.0);
                                        let new_cols = (avail_w / char_w_px).floor() as u16;
                                        let new_rows = (avail_h / line_h_px).floor() as u16;
                                        let key = (new_rows, new_cols);
                                        if last_measured.get() != key
                                            && new_cols >= 24
                                            && new_rows >= 8
                                        {
                                            last_measured.set(key);
                                            let eh = entity_handle.clone();
                                            window.defer(cx, move |_, cx| {
                                                let _ = eh.update(cx, |app, cx| {
                                                    app.ssh_resize_terminal_tab(
                                                        tab_id, new_rows, new_cols, cx,
                                                    );
                                                });
                                            });
                                        }
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .inset_0(),
                            )
                            // Single-pass GPUI StyledText Terminal Rows (1 text element per row!)
                            .child(
                                div()
                                    .size_full()
                                    .font_family("Cascadia Mono")
                                    .text_size(px(font_px))
                                    .line_height(px(line_h_px))
                                    .flex()
                                    .flex_col()
                                    .children(styled_rows.into_iter().map(|row| {
                                        div()
                                            .h(px(line_h_px))
                                            .w_full()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .child(
                                                StyledText::new(row.text)
                                                    .with_highlights(row.highlights),
                                            )
                                    })),
                            )
                            // Subtle unfocused hint pill
                            .when(!is_focused && connected, |el| {
                                el.child(
                                    div()
                                        .absolute()
                                        .right_3()
                                        .bottom_2()
                                        .px_2p5()
                                        .py_1()
                                        .rounded(px(6.))
                                        .bg(hsla(0., 0., 0., 0.58))
                                        .border_1()
                                        .border_color(hsla(0., 0., 1., 0.14))
                                        .text_size(px(11.))
                                        .text_color(rgb(0xd6deeb))
                                        .child("点击终端输入 · 拖选/双击自动复制 · 右键菜单 · Ctrl+Shift+V 粘贴"),
                                )
                            }),
                    )
                    // Termius-style collapsible right Theme & Font Drawer
                    .when(drawer_w > 1.0, |el| {
                        el.child(
                            div()
                                .w(px(drawer_w))
                                .h_full()
                                .flex_shrink_0()
                                .overflow_hidden()
                                .opacity(drawer_op)
                                .bg(p.surface_subtle)
                                .border_l_1()
                                .border_color(p.border)
                                .p_3()
                                .overflow_y_scrollbar()
                                .flex()
                                .flex_col()
                                .gap_3()
                                // Font size stepper (persisted!)
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_size(px(12.5))
                                                .child("字体大小"),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    Button::new("term-font-minus")
                                                        .ghost()
                                                        .xsmall()
                                                        .label("A-")
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.adjust_terminal_font(-1.0, cx);
                                                        })),
                                                )
                                                .child(
                                                    div()
                                                        .font_family("Cascadia Mono")
                                                        .text_size(px(11.5))
                                                        .px_1()
                                                        .child(format!(
                                                            "{}px",
                                                            self.settings.terminal_font_size as u32
                                                        )),
                                                )
                                                .child(
                                                    Button::new("term-font-plus")
                                                        .ghost()
                                                        .xsmall()
                                                        .label("A+")
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.adjust_terminal_font(1.0, cx);
                                                        })),
                                                ),
                                        ),
                                )
                                // Copy-on-select toggle (persisted!)
                                .child(
                                    Button::new("term-copy-on-sel")
                                        .ghost()
                                        .xsmall()
                                        .label(if self.settings.copy_on_select {
                                            "☑ 选中文本后自动复制"
                                        } else {
                                            "☐ 选中文本后自动复制"
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.settings.copy_on_select =
                                                !this.settings.copy_on_select;
                                            let _ = this.vault.save_settings(&this.settings);
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_size(px(12.5))
                                        .child("终端配色 (Termius Themes)"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap_1p5()
                                        .children(TERMINAL_THEMES.iter().enumerate().map(
                                            |(i, th)| {
                                                let active = self.settings.terminal_theme == th.id;
                                                let tid = th.id;
                                                div()
                                                    .id(("term-th-item", i))
                                                    .p_2()
                                                    .rounded(px(6.))
                                                    .cursor_pointer()
                                                    .bg(if active { p.accent_soft } else { p.layer })
                                                    .border_1()
                                                    .border_color(if active {
                                                        Hsla::from(p.accent)
                                                    } else {
                                                        p.border
                                                    })
                                                    .hover(|s| s.bg(p.hover_strong))
                                                    .flex()
                                                    .items_center()
                                                    .gap_2p5()
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.set_terminal_theme(tid, cx);
                                                    }))
                                                    .child(
                                                        div()
                                                            .w(px(40.))
                                                            .h(px(26.))
                                                            .rounded(px(4.))
                                                            .bg(rgb(th.bg))
                                                            .border_1()
                                                            .border_color(p.border_strong)
                                                            .p_1()
                                                            .flex()
                                                            .flex_col()
                                                            .justify_between()
                                                            .child(
                                                                div()
                                                                    .flex()
                                                                    .gap(px(2.))
                                                                    .child(
                                                                        div()
                                                                            .w(px(10.))
                                                                            .h(px(3.))
                                                                            .rounded(px(1.))
                                                                            .bg(rgb(th.ansi[2])),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .w(px(14.))
                                                                            .h(px(3.))
                                                                            .rounded(px(1.))
                                                                            .bg(rgb(th.ansi[4])),
                                                                    ),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex()
                                                                    .gap(px(2.))
                                                                    .child(
                                                                        div()
                                                                            .w(px(16.))
                                                                            .h(px(3.))
                                                                            .rounded(px(1.))
                                                                            .bg(rgb(th.fg)),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .w(px(5.))
                                                                            .h(px(3.))
                                                                            .rounded(px(1.))
                                                                            .bg(rgb(th.cursor)),
                                                                    ),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .text_size(px(12.))
                                                            .font_weight(if active {
                                                                FontWeight::SEMIBOLD
                                                            } else {
                                                                FontWeight::NORMAL
                                                            })
                                                            .text_color(if active {
                                                                p.accent
                                                            } else {
                                                                p.ink
                                                            })
                                                            .child(th.name),
                                                    )
                                            },
                                        )),
                                )
                                .child(
                                    div()
                                        .pt_2()
                                        .border_t_1()
                                        .border_color(p.border)
                                        .text_size(px(11.))
                                        .text_color(p.ink_3)
                                        .child("支持鼠标拖选/双击选词/三击选行、vim/htop、Tab 补全、滚轮 3000 行回看、Ctrl+Shift+C/V。"),
                                ),
                        )
                    }),
            )
            .into_any_element()
    }
}

fn pos_to_cell(
    pos: Point<Pixels>,
    origin_x: f32,
    origin_y: f32,
    char_w_px: f32,
    line_h_px: f32,
    rows: u16,
    cols: u16,
) -> (u16, u16) {
    let lx = (f32::from(pos.x) - origin_x - TERM_PAD_X).max(0.0);
    let ly = (f32::from(pos.y) - origin_y - TERM_PAD_Y).max(0.0);
    let c = (lx / char_w_px).floor() as u16;
    let r = (ly / line_h_px).floor() as u16;
    (
        r.min(rows.saturating_sub(1)),
        c.min(cols.saturating_sub(1)),
    )
}

fn term_bar_btn(
    id: (&'static str, usize),
    label: &'static str,
    fg: Rgba,
    hover_bg: Hsla,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px_2()
        .py(px(3.))
        .rounded(px(5.))
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .text_size(px(11.5))
        .text_color(fg)
        .on_click(on_click)
        .child(label)
}
