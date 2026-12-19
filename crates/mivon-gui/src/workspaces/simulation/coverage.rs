//! 18 — Coverage: functional dan code coverage.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let cov = &state.coverage;
    let fsm_percent = if cov.fsm_signals == 0 {
        0.0
    } else {
        cov.fsm_states as f64 / cov.fsm_signals as f64 * 100.0
    };

    let mut rows = div().flex().flex_col();
    if state.coverage_bins.is_empty() {
        rows = rows.child(common::empty_state(
            "Tidak ada coverage bin — jalankan simulasi (F5)",
        ));
    } else {
        for bin in &state.coverage_bins {
            let selected = state.selected_row == Some(SelectedRow::CoverageBin(bin.name.clone()));
            let name = bin.name.clone();
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::CoverageBin(name.clone()));
                    cx.notify();
                }),
            );
            rows = rows.child(
                row.child(common::flex_cell(bin.name.clone()))
                    .child(common::col(bin.cover_type.clone(), 90.0))
                    .child(common::col(bin.covered.to_string(), 70.0))
                    .child(common::col(bin.total.to_string(), 70.0))
                    .child(common::col(bin.hit_count.to_string(), 70.0))
                    .child(common::col(
                        if bin.is_covered {
                            "Covered"
                        } else {
                            "Uncovered"
                        },
                        90.0,
                    )),
            );
        }
    }

    common::page(
        PageId::SimCoverage,
        format!(
            "line {:.1}% · branch {:.1}% · toggle {:.1}%",
            cov.line_percent(),
            cov.branch_percent,
            cov.toggle_percent()
        ),
    )
    .child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .id("coverage-scroll")
            .overflow_y_scroll()
            .px(px(theme::SP3))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(theme::SP3))
                    .flex_shrink_0()
                    .py(px(theme::SP2))
                    .child(common::kv("Line", format!("{:.1}%", cov.line_percent())))
                    .child(common::kv("Branch", format!("{:.1}%", cov.branch_percent)))
                    .child(common::kv(
                        "Toggle",
                        format!("{:.1}%", cov.toggle_percent()),
                    ))
                    .child(common::kv("FSM", format!("{:.1}%", fsm_percent)))
                    .child(common::kv("Covergroups", cov.covergroups.len().to_string())),
            )
            .child(
                table::header_row()
                    .child(common::flex_cell("Bin"))
                    .child(common::col("Type", 90.0))
                    .child(common::col("Covered", 70.0))
                    .child(common::col("Total", 70.0))
                    .child(common::col("Hits", 70.0))
                    .child(common::col("Status", 90.0)),
            )
            .child(rows),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    if let Some(SelectedRow::CoverageBin(name)) = &state.selected_row {
        if let Some(bin) = state.coverage_bins.iter().find(|b| &b.name == name) {
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(common::kv("Bin", bin.name.clone()))
                .child(common::kv("Type", bin.cover_type.clone()))
                .child(common::kv(
                    "Covered / total",
                    format!("{} / {}", bin.covered, bin.total),
                ))
                .child(common::kv("Hit count", bin.hit_count.to_string()))
                .child(common::kv(
                    "Status",
                    if bin.is_covered {
                        "Covered"
                    } else {
                        "Uncovered"
                    },
                ))
                .into_any_element();
        }
    }
    let cov = &state.coverage;
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv(
            "Line items",
            format!("{} / {}", cov.line_hits, cov.line_items),
        ))
        .child(common::kv(
            "Branch",
            format!("{} / {}", cov.branch_covered, cov.branch_total),
        ))
        .child(common::kv(
            "Toggle signals",
            format!("{} / {}", cov.toggle_transitions, cov.toggle_signals),
        ))
        .child(common::kv(
            "FSM states",
            format!("{} / {}", cov.fsm_states, cov.fsm_signals),
        ))
        .into_any_element()
}
