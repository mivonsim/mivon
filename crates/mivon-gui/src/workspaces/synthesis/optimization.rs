//! 26 — Logic Optimization: ringkasan pass optimizer SIR.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::{run_button, scroll_body};

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    if state.design.is_none() {
        return super::no_design(PageId::SynthLogicOptimization);
    }
    let Some(data) = &state.synth_data else {
        return super::no_synth(PageId::SynthLogicOptimization, cx);
    };
    let before = data.sir_nodes_before;
    let after = data.sir_nodes_after;
    let removed = before.saturating_sub(after);

    let mut rows = div().flex().flex_col();
    if data.opt_passes.is_empty() {
        rows = rows.child(common::empty_state("Tidak ada pass optimizer dijalankan"));
    } else {
        for (idx, p) in data.opt_passes.iter().enumerate() {
            let selected = state.selected_row == Some(SelectedRow::SynthOptPass(idx));
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::SynthOptPass(idx));
                    cx.notify();
                }),
            );
            let delta = p.after as isize - p.before as isize;
            rows = rows.child(
                row.child(common::flex_cell(p.name.clone()))
                    .child(common::col(p.before.to_string(), 72.0))
                    .child(common::col(p.after.to_string(), 72.0))
                    .child(common::col(format!("{:+}", delta), 72.0))
                    .child(common::col(p.changed.to_string(), 72.0)),
            );
        }
    }

    let mut skipped = div().flex().flex_col();
    if data.skipped.is_empty() {
        skipped = skipped.child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_SM))
                .child("Tidak ada konstruk yang dilewati"),
        );
    } else {
        for s in data.skipped.iter().take(60) {
            skipped = skipped.child(common::mono(format!("• {}", s)));
        }
    }

    common::page(
        PageId::SynthLogicOptimization,
        format!("{} → {} node SIR", before, after),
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
            .child(run_button(cx))
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child("Preset: fpga (ConstFold, ArithmeticSimplify, MuxSimplify, CSE, DCE)"),
            ),
    )
    .child(
        scroll_body("synth-opt-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap(px(theme::SP3))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(common::card(
                                "Before / After",
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(theme::SP1))
                                    .child(common::kv("Nodes before", before.to_string()))
                                    .child(common::kv("Nodes after", after.to_string()))
                                    .child(common::kv(
                                        "Removed",
                                        format!("{} node", removed),
                                    ))
                                    .child(common::kv(
                                        "Passes",
                                        data.opt_passes.len().to_string(),
                                    )),
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(common::card(
                                "Skipped constructs",
                                skipped,
                            )),
                    ),
            )
            .child(common::card(
                "Passes",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::flex_cell("Pass"))
                            .child(common::col("Before", 72.0))
                            .child(common::col("After", 72.0))
                            .child(common::col("Delta", 72.0))
                            .child(common::col("Rewrite", 72.0)),
                    )
                    .child(rows),
            )),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    let Some(data) = &state.synth_data else {
        return div()
            .flex()
            .flex_col()
            .child(common::kv("Status", "belum synth"))
            .into_any_element();
    };
    if let Some(SelectedRow::SynthOptPass(idx)) = &state.selected_row {
        if let Some(p) = data.opt_passes.get(*idx) {
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(
                    div()
                        .text_color(theme::text())
                        .text_size(px(theme::FONT_SM))
                        .child(format!("Pass: {}", p.name)),
                )
                .child(common::kv("Nodes before", p.before.to_string()))
                .child(common::kv("Nodes after", p.after.to_string()))
                .child(common::kv(
                    "Delta",
                    format!("{:+}", p.after as isize - p.before as isize),
                ))
                .child(common::kv("Rewrite", p.changed.to_string()))
                .into_any_element();
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child("Optimization result"),
        )
        .child(common::kv("Nodes before", data.sir_nodes_before.to_string()))
        .child(common::kv("Nodes after", data.sir_nodes_after.to_string()))
        .child(common::kv(
            "Removed",
            data.sir_nodes_before
                .saturating_sub(data.sir_nodes_after)
                .to_string(),
        ))
        .child(common::kv("Passes", data.opt_passes.len().to_string()))
        .child(common::kv(
            "Rewrites",
            data.opt_passes
                .iter()
                .map(|p| p.changed)
                .sum::<usize>()
                .to_string(),
        ))
        .into_any_element()
}
