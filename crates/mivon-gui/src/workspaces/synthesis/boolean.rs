//! 27 — Boolean Analysis: ekspresi Boolean, literal, dan logic depth per net.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::{filter_box, scroll_body};

const MAX_ROWS: usize = 150;

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    if state.design.is_none() {
        return super::no_design(PageId::SynthBooleanAnalysis);
    }
    let Some(data) = &state.synth_data else {
        return super::no_synth(PageId::SynthBooleanAnalysis, cx);
    };
    let filter = state.synth_filter.to_lowercase();
    let matched: Vec<&crate::state::BooleanRow> = data
        .boolean_rows
        .iter()
        .filter(|r| {
            filter.is_empty()
                || r.net.to_lowercase().contains(&filter)
                || r.expr.to_lowercase().contains(&filter)
        })
        .collect();
    let total = matched.len();
    let visible = total.min(MAX_ROWS);

    let mut rows = div().flex().flex_col();
    if data.boolean_rows.is_empty() {
        rows = rows.child(common::empty_state(
            "Tidak ada ekspresi Boolean — netlist generik kosong",
        ));
    } else if matched.is_empty() {
        rows = rows.child(common::empty_state("Tidak ada net cocok filter"));
    } else {
        for r in matched.iter().take(visible) {
            let selected = state.selected_row == Some(SelectedRow::BooleanNet(r.net.clone()));
            let net = r.net.clone();
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::BooleanNet(net.clone()));
                    cx.notify();
                }),
            );
            rows = rows.child(
                row.child(common::col(r.net.clone(), 150.0))
                    .child(common::flex_cell(r.expr.clone()))
                    .child(common::col(r.literals.to_string(), 64.0))
                    .child(common::col(r.depth.to_string(), 56.0)),
            );
        }
        if total > visible {
            rows = rows.child(
                div()
                    .flex_shrink_0()
                    .px(px(theme::SP2))
                    .py(px(2.0))
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(format!("… {} net lainnya", total - visible)),
            );
        }
    }

    common::page(
        PageId::SynthBooleanAnalysis,
        format!("{} net · {} ditampilkan", total, visible),
    )
    .child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .flex_shrink_0()
            .px(px(theme::SP3))
            .py(px(theme::SP2))
            .child(filter_box(&state.synth_filter)),
    )
    .child(
        scroll_body("synth-boolean-scroll")
            .py(px(theme::SP3))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("Net", 150.0))
                            .child(common::flex_cell("Expr"))
                            .child(common::col("Lit", 64.0))
                            .child(common::col("Depth", 56.0)),
                    )
                    .child(rows),
            ),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    if let Some(SelectedRow::BooleanNet(name)) = &state.selected_row {
        if let Some(data) = &state.synth_data {
            if let Some(row) = data.boolean_rows.iter().find(|r| &r.net == name) {
                return div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SP1))
                    .child(
                        div()
                            .text_color(theme::text())
                            .text_size(px(theme::FONT_SM))
                            .child(format!("Net: {}", row.net)),
                    )
                    .child(common::kv("Expr", row.expr.clone()))
                    .child(common::kv("Literals", row.literals.to_string()))
                    .child(common::kv("Depth", row.depth.to_string()))
                    .child(common::kv(
                        "Truth table",
                        "belum tersedia (evaluasi Boolean per-net belum diekspos)",
                    ))
                    .into_any_element();
            }
        }
    }
    let data = state.synth_data.as_ref();
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv(
            "Nets",
            data.map(|d| d.boolean_rows.len().to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .child(common::kv(
            "Max depth",
            data.map(|d| d.max_depth.to_string())
                .unwrap_or_else(|| "—".to_string()),
        ))
        .into_any_element()
}
