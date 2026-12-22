use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use keystone_vault::ConnectionKind;

use crate::app::KeystoneApp;
use crate::motion::{animate_f32, ease_enter, ease_move, ease_out, progress_sweep_bar};
use crate::theme::ArgusPalette;
use crate::views::{pill_badge, section_card};

impl KeystoneApp {
    pub fn render_database(
        &self,
        p: &ArgusPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let reduced = self.is_reduced_motion(cx);
        let insp_w = animate_f32(
            "db-inspector-width",
            if self.show_inspector { 320.0 } else { 0.0 },
            240,
            ease_move,
            reduced,
            window,
            cx,
        );
        let insp_op = animate_f32(
            "db-inspector-opacity",
            if self.show_inspector { 1.0 } else { 0.0 },
            190,
            ease_out,
            reduced,
            window,
            cx,
        );
        let db_conns: Vec<_> = self
            .connections
            .iter()
            .filter(|c| c.kind.is_database())
            .cloned()
            .collect();

        let table_kw = self
            .db_table_filter
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();
        let visible_tables: Vec<_> = self
            .db_tables
            .iter()
            .filter(|t| {
                table_kw.is_empty() || t.name.to_ascii_lowercase().contains(&table_kw)
            })
            .cloned()
            .collect();

        let active_profile = self
            .db_selected_alias
            .as_deref()
            .and_then(|a| self.connections.iter().find(|c| c.alias == a))
            .cloned();

        div()
            .size_full()
            .flex()
            .flex_row()
            .min_h_0()
            // Left 248px Schema / Key Rail (matching Argus deviceRailWidth)
            .child(
                div()
                    .w(px(248.))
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
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_size(px(12.))
                                            .child("数据源"),
                                    )
                                    .child(
                                        Button::new("db-new-btn")
                                            .ghost()
                                            .xsmall()
                                            .label("+ 新建")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_new_connection_form(
                                                    ConnectionKind::MySql,
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap_1()
                                    .children(if db_conns.is_empty() {
                                        vec![
                                            div()
                                                .text_size(px(11.))
                                                .text_color(p.ink_3)
                                                .child("暂无数据库连接")
                                                .into_any_element(),
                                        ]
                                    } else {
                                        db_conns
                                            .iter()
                                            .enumerate()
                                            .map(|(i, c)| {
                                                let active = self.db_selected_alias.as_deref()
                                                    == Some(&c.alias);
                                                let al = c.alias.clone();
                                                div()
                                                    .id(("db-src", i))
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
                                                    .text_color(if active { p.accent } else { p.ink })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.db_load_schema(al.clone(), cx);
                                                    }))
                                                    .child(format!(
                                                        "{} ({})",
                                                        c.alias,
                                                        c.kind.display_name()
                                                    ))
                                                    .into_any_element()
                                            })
                                            .collect()
                                    }),
                            ),
                    )
                    // Database selector pills
                    .when(!self.db_databases.is_empty(), |el| {
                        el.child(
                            div()
                                .p_2p5()
                                .border_b_1()
                                .border_color(p.border)
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(p.ink_3)
                                        .child("数据库 / Schema"),
                                )
                                .child(
                                    div()
                                        .max_h(px(84.))
                                        .overflow_y_scrollbar()
                                        .flex()
                                        .flex_wrap()
                                        .gap_1()
                                        .children(self.db_databases.iter().enumerate().map(
                                            |(i, db)| {
                                                let active = self.db_selected_database.as_deref()
                                                    == Some(db.as_str());
                                                let db_c = db.clone();
                                                div()
                                                    .id(("db-sch", i))
                                                    .px_1p5()
                                                    .py(px(2.))
                                                    .rounded(px(4.))
                                                    .cursor_pointer()
                                                    .bg(if active { p.accent_soft } else { p.layer })
                                                    .text_size(px(11.))
                                                    .text_color(if active { p.accent } else { p.ink_2 })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        this.db_select_database(db_c.clone(), cx);
                                                    }))
                                                    .child(db.clone())
                                            },
                                        )),
                                ),
                        )
                    })
                    // Table / Key list
                    .child(
                        div()
                            .p_2()
                            .border_b_1()
                            .border_color(p.border)
                            .child(Input::new(&self.db_table_filter).xsmall()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .overflow_y_scrollbar()
                            .p_1p5()
                            .children(if visible_tables.is_empty() {
                                vec![
                                    div()
                                        .p_4()
                                        .text_center()
                                        .text_size(px(11.))
                                        .text_color(p.ink_3)
                                        .child("点击上方数据源加载表 / Key 列表")
                                        .into_any_element(),
                                ]
                            } else {
                                visible_tables
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, t)| {
                                        let active = self.db_selected_table.as_deref()
                                            == Some(t.name.as_str());
                                        let tn = t.name.clone();
                                        div()
                                            .id(("db-tbl", i))
                                            .px_2()
                                            .py_1p5()
                                            .rounded(px(5.))
                                            .cursor_pointer()
                                            .bg(if active { p.accent_soft } else { hsla(0., 0., 0., 0.) })
                                            .hover(|s| s.bg(p.hover))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.db_inspect_table(tn.clone(), window, cx);
                                            }))
                                            .child(
                                                div()
                                                    .font_family("Cascadia Mono")
                                                    .text_size(px(12.))
                                                    .text_color(if active { p.accent } else { p.ink })
                                                    .truncate()
                                                    .child(t.name),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(10.))
                                                    .text_color(p.ink_3)
                                                    .child(t.extra.unwrap_or(t.table_type)),
                                            )
                                            .into_any_element()
                                    })
                                    .collect()
                            }),
                    ),
            )
            // Center: Split SQL/Redis Editor + Dense Result Table
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    // 48px Toolbar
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
                                    .gap_2()
                                    .child(
                                        Button::new("db-run-btn")
                                            .primary()
                                            .small()
                                            .icon(IconName::Play)
                                            .label(if self.db_running { "执行中..." } else { "执行查询" })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.db_run_query(cx);
                                            })),
                                    )
                                    .when_some(active_profile.clone(), |el, prof| {
                                        el.child(pill_badge(
                                            p,
                                            format!(
                                                "{} · {}",
                                                prof.alias,
                                                prof.kind.display_name()
                                            ),
                                            p.kind_color(prof.kind),
                                        ))
                                        .when_some(prof.jump_host_alias, |el, j| {
                                            el.child(pill_badge(
                                                p,
                                                format!("SSH隧道: {j}"),
                                                p.success,
                                            ))
                                        })
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .when_some(self.db_result.clone(), |el, qr| {
                                        let qr_copy = qr.clone();
                                        el.child(
                                            div()
                                                .font_family("Cascadia Mono")
                                                .text_size(px(11.))
                                                .text_color(p.ink_2)
                                                .child(format!(
                                                    "{} 行 · {} ms",
                                                    qr.rows.len(),
                                                    qr.elapsed_ms
                                                )),
                                        )
                                        .child(
                                            Button::new("db-copy-json")
                                                .ghost()
                                                .xsmall()
                                                .icon(IconName::Copy)
                                                .label("复制 JSON")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    if let Ok(txt) = serde_json::to_string_pretty(&qr_copy) {
                                                        cx.write_to_clipboard(ClipboardItem::new_string(txt));
                                                        this.set_banner("已复制查询结果 JSON 到剪贴板", false, cx);
                                                    }
                                                })),
                                        )
                                    }),
                            ),
                    )
                    // Editor Box + Fluent Progress Sweep while executing query
                    .child(
                        div()
                            .h(px(176.))
                            .p_3()
                            .border_b_1()
                            .border_color(p.border)
                            .bg(p.card_bg)
                            .child(Textarea::new(&self.db_query_input).h_full()),
                    )
                    .when(self.db_running, |el| {
                        el.child(progress_sweep_bar("db-query-sweep", p.accent))
                    })
                    // Error bar
                    .when_some(self.db_error.clone(), |el, err| {
                        el.child(
                            div()
                                .px_4()
                                .py_2()
                                .bg(p.danger_soft)
                                .border_b_1()
                                .border_color(p.danger)
                                .font_family("Cascadia Mono")
                                .text_size(px(12.))
                                .text_color(p.danger)
                                .child(err),
                        )
                    })
                    // Results Area
                    .child(self.render_db_result_table(p, reduced, cx)),
            )
            // Right Inspector: Smoothly animated Table Schema / DDL or Selected Row JSON
            .when(insp_w > 1.0, |el| {
                el.child(
                    div()
                        .w(px(insp_w))
                        .h_full()
                        .flex_shrink_0()
                        .overflow_hidden()
                        .opacity(insp_op)
                        .child(self.render_db_inspector(p)),
                )
            })
    }

    fn render_db_result_table(
        &self,
        p: &ArgusPalette,
        reduced: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(qr) = &self.db_result else {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(p.ink_3)
                .child("在上方输入 SQL 或 Redis 命令并点击「执行查询」")
                .into_any_element();
        };

        if qr.columns.is_empty() {
            return div()
                .flex_1()
                .p_6()
                .text_color(p.success)
                .font_family("Cascadia Mono")
                .child(
                    qr.notice
                        .clone()
                        .unwrap_or_else(|| format!("执行成功 ({} ms)", qr.elapsed_ms)),
                )
                .into_any_element();
        }

        let col_count = qr.columns.len().max(1);
        let col_w = px((860.0 / (col_count as f32)).clamp(110.0, 260.0));

        let table = div()
            .flex_1()
            .min_h_0()
            .overflow_scrollbar()
            .flex()
            .flex_col()
            .when_some(qr.notice.clone(), |el, n| {
                el.child(
                    div()
                        .px_4()
                        .py_1()
                        .bg(p.warn_soft)
                        .text_size(px(11.))
                        .text_color(p.warn)
                        .child(n),
                )
            })
            // Header row
            .child(
                div()
                    .flex()
                    .flex_row()
                    .bg(p.surface_subtle)
                    .border_b_1()
                    .border_color(p.border_strong)
                    .child(
                        div()
                            .w(px(44.))
                            .flex_shrink_0()
                            .px_2()
                            .py_1p5()
                            .text_size(px(11.))
                            .text_color(p.ink_3)
                            .child("#"),
                    )
                    .children(qr.columns.iter().map(|c| {
                        div()
                            .w(col_w)
                            .flex_shrink_0()
                            .px_2()
                            .py_1p5()
                            .border_l_1()
                            .border_color(p.border)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(12.))
                            .truncate()
                            .child(c.name.clone())
                    })),
            )
            // Data rows
            .children(qr.rows.iter().enumerate().map(|(r_idx, row)| {
                let selected = self.db_selected_row == Some(r_idx);
                div()
                    .id(("db-res-row", r_idx))
                    .flex()
                    .flex_row()
                    .border_b_1()
                    .border_color(p.border)
                    .bg(if selected {
                        p.accent_soft
                    } else if r_idx % 2 == 1 {
                        p.layer
                    } else {
                        hsla(0., 0., 0., 0.)
                    })
                    .hover(|s| s.bg(p.hover))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.db_selected_row = Some(r_idx);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .w(px(44.))
                            .flex_shrink_0()
                            .px_2()
                            .py_1()
                            .font_family("Cascadia Mono")
                            .text_size(px(11.))
                            .text_color(p.ink_3)
                            .child((r_idx + 1).to_string()),
                    )
                    .children(row.iter().map(|cell| {
                        let is_null = cell.is_none();
                        let txt = cell.clone().unwrap_or_else(|| "NULL".into());
                        div()
                            .w(col_w)
                            .flex_shrink_0()
                            .px_2()
                            .py_1()
                            .border_l_1()
                            .border_color(p.border)
                            .font_family("Cascadia Mono")
                            .text_size(px(12.))
                            .text_color(if is_null { p.ink_3 } else { p.ink })
                            .truncate()
                            .child(txt)
                    }))
            }));

        if reduced {
            table.into_any_element()
        } else {
            table
                .with_animation(
                    ElementId::NamedInteger("db-res-in".into(), self.db_result_seq),
                    Animation::new(Duration::from_millis(180)).with_easing(ease_enter),
                    |el, d| el.opacity(0.3 + 0.7 * d).mt(px(6.0 * (1.0 - d))),
                )
                .into_any_element()
        }
    }

    fn render_db_inspector(&self, p: &ArgusPalette) -> impl IntoElement {
        div()
            .w(px(320.))
            .h_full()
            .flex_shrink_0()
            .bg(p.surface_subtle)
            .border_l_1()
            .border_color(p.border)
            .p_3()
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(13.))
                    .child("对象结构与行详情"),
            )
            // Selected row detail
            .when_some(
                self.db_selected_row
                    .and_then(|i| self.db_result.as_ref().and_then(|qr| qr.rows.get(i).map(|r| (qr, r)))),
                |el, (qr, row)| {
                    el.child(
                        section_card(p)
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(p.accent)
                                    .child("选中行详情"),
                            )
                            .children(qr.columns.iter().zip(row.iter()).map(|(c, v)| {
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(px(10.))
                                            .text_color(p.ink_3)
                                            .child(c.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .font_family("Cascadia Mono")
                                            .text_size(px(11.))
                                            .child(v.clone().unwrap_or_else(|| "NULL".into())),
                                    )
                            })),
                    )
                },
            )
            // Table schema columns
            .when_some(self.db_table_desc.clone(), |el, desc| {
                el.child(
                    section_card(p)
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(12.))
                                .child(format!("表结构：{}", desc.table_name)),
                        )
                        .children(desc.columns.into_iter().map(|col| {
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .font_family("Cascadia Mono")
                                        .text_size(px(11.))
                                        .child(col.name),
                                )
                                .child(
                                    div()
                                        .font_family("Cascadia Mono")
                                        .text_size(px(10.))
                                        .text_color(p.ink_3)
                                        .child(format!(
                                            "{}{}",
                                            col.data_type,
                                            if col.key.is_empty() {
                                                String::new()
                                            } else {
                                                format!(" [{}]", col.key)
                                            }
                                        )),
                                )
                        })),
                )
            })
    }
}
