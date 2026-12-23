use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use crate::app::{ContextMenuTarget, DbWorkspaceTab, KeystoneApp};
use crate::motion::{animate_f32, ease_enter, ease_move, ease_out, progress_sweep_bar};
use crate::theme::ArgusPalette;
use crate::views::{pill_badge, section_card};

impl KeystoneApp {
    /// Full-bleed Multi-Tab Database Studio:
    /// - Left 248px Schema / Key Rail with 1-click LIMIT 100 auto-preview
    /// - Top toolbar with `Ctrl+Enter` execute, inline result filter, CSV & JSON export
    /// - Interactive result grid with cell highlight, double-click cell copy & right-click context menu
    /// - Animated 320px Inspector with selected row fields + column schema + DDL
    pub fn render_fullbleed_db_tab(
        &self,
        p: &ArgusPalette,
        tab_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let reduced = self.is_reduced_motion(cx);
        let Some(tab) = self.db_tabs.iter().find(|t| t.id == tab_id) else {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(p.ink_3)
                .child("数据库标签页已关闭")
                .into_any_element();
        };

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

        let active_profile = self
            .connections
            .iter()
            .find(|c| c.alias == tab.alias)
            .cloned();

        let table_kw = tab.table_filter.read(cx).value().trim().to_ascii_lowercase();
        let visible_tables: Vec<_> = tab
            .tables
            .iter()
            .filter(|t| table_kw.is_empty() || t.name.to_ascii_lowercase().contains(&table_kw))
            .cloned()
            .collect();

        let table_filter = tab.table_filter.clone();
        let query_input = tab.query_input.clone();
        let result_filter = tab.result_filter.clone();

        div()
            .size_full()
            .flex()
            .flex_row()
            .min_h_0()
            // Left 248px Schema / Key Rail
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
                    // Connection Header + Refresh
                    .child(
                        div()
                            .p_3()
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
                                    .min_w_0()
                                    .when_some(active_profile.as_ref(), |el, prof| {
                                        el.child(pill_badge(
                                            p,
                                            prof.kind.display_name(),
                                            p.kind_color(prof.kind),
                                        ))
                                    })
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_size(px(12.5))
                                            .truncate()
                                            .child(tab.alias.clone()),
                                    ),
                            )
                            .child(
                                Button::new(("db-refresh-schema", tab_id as usize))
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::RefreshCw)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.db_load_schema_in_tab(tab_id, cx);
                                    })),
                            ),
                    )
                    // Database / Schema Switcher Pills
                    .when(!tab.databases.is_empty(), |el| {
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
                                        .max_h(px(88.))
                                        .overflow_y_scrollbar()
                                        .flex()
                                        .flex_wrap()
                                        .gap_1()
                                        .children(tab.databases.iter().enumerate().map(|(i, db)| {
                                            let active = tab.selected_database.as_deref()
                                                == Some(db.as_str());
                                            let db_c = db.clone();
                                            div()
                                                .id(("db-sch", (tab_id as usize) * 1000 + i))
                                                .px_1p5()
                                                .py(px(2.))
                                                .rounded(px(4.))
                                                .cursor_pointer()
                                                .bg(if active { p.accent_soft } else { p.layer })
                                                .text_size(px(11.))
                                                .text_color(if active { p.accent } else { p.ink_2 })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.db_select_database_in_tab(
                                                        tab_id,
                                                        db_c.clone(),
                                                        cx,
                                                    );
                                                }))
                                                .child(db.clone())
                                        })),
                                ),
                        )
                    })
                    // Table / Key Search Input
                    .child(
                        div()
                            .p_2()
                            .border_b_1()
                            .border_color(p.border)
                            .child(Input::new(&table_filter).xsmall()),
                    )
                    // Table / Key List (1-click runs LIMIT 100 preview!)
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
                                        .child("暂无表或 Key，点击上方刷新图标重试")
                                        .into_any_element(),
                                ]
                            } else {
                                visible_tables
                                    .into_iter()
                                    .enumerate()
                                    .map(|(i, t)| {
                                        let active = tab.selected_table.as_deref()
                                            == Some(t.name.as_str());
                                        let tn = t.name.clone();
                                        div()
                                            .id(("db-tbl", (tab_id as usize) * 10000 + i))
                                            .px_2()
                                            .py_1p5()
                                            .rounded(px(5.))
                                            .cursor_pointer()
                                            .bg(if active {
                                                p.accent_soft
                                            } else {
                                                hsla(0., 0., 0., 0.)
                                            })
                                            .hover(|s| s.bg(p.hover))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.db_preview_table_in_tab(
                                                    tab_id,
                                                    tn.clone(),
                                                    window,
                                                    cx,
                                                );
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
            // Center: Split SQL/Redis Editor + Filterable Result Table
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    // 46px Toolbar
                    .child(
                        div()
                            .h(px(46.))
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
                                    .gap_2()
                                    .child(
                                        Button::new(("db-run-btn", tab_id as usize))
                                            .primary()
                                            .small()
                                            .icon(IconName::Play)
                                            .label(if tab.running {
                                                "执行中..."
                                            } else {
                                                "执行 (Ctrl+Enter)"
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.db_run_query_in_tab(tab_id, cx);
                                            })),
                                    )
                                    .when_some(active_profile.clone(), |el, prof| {
                                        el.when_some(prof.jump_host_alias, |el, j| {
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
                                    .when_some(tab.result.clone(), |el, qr| {
                                        let qr_copy = qr.clone();
                                        el.child(
                                            div()
                                                .w(px(180.))
                                                .child(Input::new(&result_filter).xsmall()),
                                        )
                                        .child(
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
                                            Button::new(("db-copy-csv", tab_id as usize))
                                                .xsmall()
                                                .label("复制 CSV")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.db_copy_csv(tab_id, cx);
                                                })),
                                        )
                                        .child(
                                            Button::new(("db-copy-json", tab_id as usize))
                                                .xsmall()
                                                .icon(IconName::Copy)
                                                .label("JSON")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    if let Ok(txt) =
                                                        serde_json::to_string_pretty(&qr_copy)
                                                    {
                                                        cx.write_to_clipboard(
                                                            ClipboardItem::new_string(txt),
                                                        );
                                                        this.set_banner(
                                                            "已复制查询结果 JSON 到剪贴板",
                                                            false,
                                                            cx,
                                                        );
                                                    }
                                                })),
                                        )
                                    }),
                            ),
                    )
                    // SQL / Redis Editor Box
                    .child(
                        div()
                            .h(px(172.))
                            .p_3()
                            .border_b_1()
                            .border_color(p.border)
                            .bg(p.card_bg)
                            .child(Textarea::new(&query_input).h_full()),
                    )
                    .when(tab.running, |el| {
                        el.child(progress_sweep_bar(
                            ("db-query-sweep", tab_id as usize),
                            p.accent,
                        ))
                    })
                    .when_some(tab.error.clone(), |el, err| {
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
                    // Filterable Result Grid
                    .child(self.render_db_result_table(p, tab, reduced, cx)),
            )
            // Right Animated 320px Inspector
            .when(insp_w > 1.0, |el| {
                el.child(
                    div()
                        .w(px(insp_w))
                        .h_full()
                        .flex_shrink_0()
                        .overflow_hidden()
                        .opacity(insp_op)
                        .child(self.render_db_inspector(p, tab, cx)),
                )
            })
            .into_any_element()
    }

    fn render_db_result_table(
        &self,
        p: &ArgusPalette,
        tab: &DbWorkspaceTab,
        reduced: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tab_id = tab.id;
        let Some(qr) = &tab.result else {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(p.ink_3)
                .child("点击左侧表名自动预览前 100 行，或在上方输入 SQL / Redis 命令按 Ctrl+Enter 执行")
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

        let kw = tab
            .result_filter
            .read(cx)
            .value()
            .trim()
            .to_ascii_lowercase();

        let visible_rows: Vec<(usize, &Vec<Option<String>>)> = qr
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                kw.is_empty()
                    || row.iter().any(|cell| {
                        cell.as_deref()
                            .unwrap_or("NULL")
                            .to_ascii_lowercase()
                            .contains(&kw)
                    })
            })
            .collect();

        let col_count = qr.columns.len().max(1);
        let col_w = px((860.0 / (col_count as f32)).clamp(112.0, 260.0));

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
            // Filtered Data Rows with Cell Selection + Double-click Copy + Right-click Context Menu
            .children(visible_rows.into_iter().enumerate().map(|(vis_i, (orig_r, row))| {
                let row_selected = tab.selected_cell.is_some_and(|(r, _)| r == orig_r);
                div()
                    .id(("db-res-row", (tab_id as usize) * 10000 + orig_r))
                    .flex()
                    .flex_row()
                    .border_b_1()
                    .border_color(p.border)
                    .bg(if row_selected {
                        p.accent_soft
                    } else if vis_i % 2 == 1 {
                        p.layer
                    } else {
                        hsla(0., 0., 0., 0.)
                    })
                    .hover(|s| s.bg(p.hover))
                    .child(
                        div()
                            .w(px(44.))
                            .flex_shrink_0()
                            .px_2()
                            .py_1()
                            .font_family("Cascadia Mono")
                            .text_size(px(11.))
                            .text_color(p.ink_3)
                            .child((orig_r + 1).to_string()),
                    )
                    .children(row.iter().enumerate().map(|(c_idx, cell)| {
                        let is_null = cell.is_none();
                        let txt = cell.clone().unwrap_or_else(|| "NULL".into());
                        let cell_selected = tab.selected_cell == Some((orig_r, c_idx));
                        div()
                            .id((
                                "db-cell",
                                (tab_id as usize) * 100000 + orig_r * 100 + c_idx,
                            ))
                            .w(col_w)
                            .flex_shrink_0()
                            .px_2()
                            .py_1()
                            .border_l_1()
                            .border_color(if cell_selected {
                                Hsla::from(p.accent)
                            } else {
                                p.border
                            })
                            .bg(if cell_selected {
                                Hsla {
                                    a: 0.22,
                                    ..Hsla::from(p.accent)
                                }
                            } else {
                                hsla(0., 0., 0., 0.)
                            })
                            .cursor_pointer()
                            .font_family("Cascadia Mono")
                            .text_size(px(12.))
                            .text_color(if is_null { p.ink_3 } else { p.ink })
                            .truncate()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                    if let Some(t) =
                                        this.db_tabs.iter_mut().find(|t| t.id == tab_id)
                                    {
                                        t.selected_cell = Some((orig_r, c_idx));
                                    }
                                    if ev.click_count >= 2 {
                                        this.db_copy_cell(tab_id, orig_r, c_idx, cx);
                                    } else {
                                        cx.notify();
                                    }
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                    if let Some(t) =
                                        this.db_tabs.iter_mut().find(|t| t.id == tab_id)
                                    {
                                        t.selected_cell = Some((orig_r, c_idx));
                                    }
                                    this.open_context_menu(
                                        ev.position,
                                        ContextMenuTarget::DbCell {
                                            tab_id,
                                            row: orig_r,
                                            col: c_idx,
                                        },
                                        cx,
                                    );
                                }),
                            )
                            .child(txt)
                    }))
            }));

        if reduced {
            table.into_any_element()
        } else {
            table
                .with_animation(
                    ElementId::NamedInteger("db-res-in".into(), tab.result_seq),
                    Animation::new(Duration::from_millis(180)).with_easing(ease_enter),
                    |el, d| el.opacity(0.3 + 0.7 * d).mt(px(6.0 * (1.0 - d))),
                )
                .into_any_element()
        }
    }

    fn render_db_inspector(
        &self,
        p: &ArgusPalette,
        tab: &DbWorkspaceTab,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tab_id = tab.id;
        let selected_row_idx = tab.selected_cell.map(|(r, _)| r);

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
                selected_row_idx.and_then(|ri| {
                    tab.result
                        .as_ref()
                        .and_then(|qr| qr.rows.get(ri).map(|r| (ri, qr, r)))
                }),
                |el, (ri, qr, row)| {
                    el.child(
                        section_card(p)
                            .p_3()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.accent)
                                            .child(format!("第 {} 行详情", ri + 1)),
                                    )
                                    .child(
                                        Button::new(("db-insp-copy-row", tab_id as usize))
                                            .ghost()
                                            .xsmall()
                                            .label("复制 JSON")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.db_copy_row_json(tab_id, ri, cx);
                                            })),
                                    ),
                            )
                            .children(qr.columns.iter().zip(row.iter()).map(|(c, v)| {
                                div()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_size(px(10.5))
                                            .text_color(p.ink_3)
                                            .child(c.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .font_family("Cascadia Mono")
                                            .text_size(px(11.5))
                                            .text_color(p.ink)
                                            .child(v.clone().unwrap_or_else(|| "NULL".into())),
                                    )
                            })),
                    )
                },
            )
            // Table schema / DDL
            .when_some(tab.table_desc.clone(), |el, desc| {
                el.child(
                    section_card(p)
                        .p_3()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("表结构：{}", desc.table_name)),
                        )
                        .children(desc.columns.into_iter().map(|col| {
                            let is_pk = !col.key.is_empty();
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .py(px(2.))
                                .border_b_1()
                                .border_color(p.border)
                                .child(
                                    div()
                                        .font_family("Cascadia Mono")
                                        .text_size(px(11.5))
                                        .text_color(if is_pk { p.accent } else { p.ink })
                                        .child(if is_pk {
                                            format!("🔑 {}", col.name)
                                        } else {
                                            col.name
                                        }),
                                )
                                .child(
                                    div()
                                        .font_family("Cascadia Mono")
                                        .text_size(px(10.5))
                                        .text_color(p.ink_3)
                                        .child(col.data_type),
                                )
                        }))
                        .when_some(desc.ddl, |el, ddl| {
                            el.child(
                                div()
                                    .mt_2()
                                    .p_2()
                                    .rounded(px(5.))
                                    .bg(p.term_bg)
                                    .font_family("Cascadia Mono")
                                    .text_size(px(10.5))
                                    .text_color(p.term_fg)
                                    .child(ddl),
                            )
                        }),
                )
            })
            .when(tab.table_desc.is_none() && selected_row_idx.is_none(), |el| {
                el.child(
                    div()
                        .py_6()
                        .text_size(px(12.))
                        .text_color(p.ink_3)
                        .child("点击左侧表名可查看列结构与 DDL；点击结果单元格可查看整行详情，双击复制单元格，右键更多操作。"),
                )
            })
    }
}
