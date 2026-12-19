//! 29 — Technology Mapping: mapping ke cell library (fpga-x7 default, EST).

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
        return super::no_design(PageId::SynthTechnologyMapping);
    }
    let Some(data) = &state.synth_data else {
        return super::no_synth(PageId::SynthTechnologyMapping, cx);
    };
    let total_cells: usize = data.tech_cells.iter().map(|c| c.count).sum();
    let area_total = data.area.as_ref().map(|a| a.area_units).unwrap_or(0.0);
    let delay_max = data
        .tech_cells
        .iter()
        .map(|c| c.delay_ns)
        .fold(0.0f64, f64::max);

    let mut rows = div().flex().flex_col();
    if data.tech_cells.is_empty() {
        rows = rows.child(common::empty_state(
            "Belum ada sel ter-mapping — netlist kosong",
        ));
    } else {
        for cell in data.tech_cells.iter() {
            let selected = state.selected_row == Some(SelectedRow::SynthCellType(cell.name.clone()));
            let name = cell.name.clone();
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::SynthCellType(name.clone()));
                    cx.notify();
                }),
            );
            let delay = if cell.delay_ns <= 0.0 {
                "—".to_string()
            } else {
                format!("{:.2} ns", cell.delay_ns)
            };
            rows = rows.child(
                row.child(common::flex_cell(cell.name.clone()))
                    .child(common::col(cell.count.to_string(), 72.0))
                    .child(common::col(format!("{:.2} u", cell.area_units), 88.0))
                    .child(common::col(delay, 96.0))
                    .child(common::col(
                        if cell.sequential { "seq" } else { "comb" },
                        56.0,
                    )),
            );
        }
    }

    let mut skipped = div().flex().flex_col();
    if data.skipped.is_empty() {
        skipped = skipped.child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_SM))
                .child("Tidak ada konstruk dilewati"),
        );
    } else {
        for s in data.skipped.iter().take(60) {
            skipped = skipped.child(common::mono(format!("• {}", s)));
        }
    }

    common::page(
        PageId::SynthTechnologyMapping,
        format!("library fpga-x7 (default) · {} sel · EST", total_cells),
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
                    .text_color(theme::text_muted())
                    .text_size(px(theme::FONT_SM))
                    .child("Target library: default (fpga-x7)"),
            )
            .child(
                div()
                    .px(px(theme::SP1))
                    .rounded_lg()
                    .border_1()
                    .border_color(theme::border())
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child("EST"),
            ),
    )
    .child(
        scroll_body("synth-mapping-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card(
                "Cell types",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::flex_cell("Cell type"))
                            .child(common::col("Count", 72.0))
                            .child(common::col("Area", 88.0))
                            .child(common::col("Delay", 96.0))
                            .child(common::col("Kind", 56.0)),
                    )
                    .child(rows),
            ))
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
                                "Mapping summary",
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(theme::SP1))
                                    .child(common::kv("Library", "default (fpga-x7)"))
                                    .child(common::kv("Total cells", total_cells.to_string()))
                                    .child(common::kv("LUT6", data.lut_count.to_string()))
                                    .child(common::kv("CARRY4", data.carry4_count.to_string()))
                                    .child(common::kv("FF", data.ff_count.to_string()))
                                    .child(common::kv(
                                        "Area total",
                                        format!("{:.2} u (EST)", area_total),
                                    ))
                                    .child(common::kv(
                                        "Delay max",
                                        format!("{:.2} ns (EST)", delay_max),
                                    ))
                                    .child(common::kv(
                                        "DAG",
                                        if data.dag_ok { "ok" } else { "violation" },
                                    )),
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(common::card("Skipped", skipped)),
                    ),
            ),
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
    if let Some(SelectedRow::SynthCellType(name)) = &state.selected_row {
        if let Some(cell) = data.tech_cells.iter().find(|c| &c.name == name) {
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(
                    div()
                        .text_color(theme::text())
                        .text_size(px(theme::FONT_SM))
                        .child(format!("Cell: {}", cell.name)),
                )
                .child(common::kv("Count", cell.count.to_string()))
                .child(common::kv(
                    "Area",
                    format!("{:.2} u (EST)", cell.area_units),
                ))
                .child(common::kv(
                    "Delay",
                    if cell.delay_ns <= 0.0 {
                        "—".to_string()
                    } else {
                        format!("{:.2} ns (EST)", cell.delay_ns)
                    },
                ))
                .child(common::kv(
                    "Kind",
                    if cell.sequential { "sequential" } else { "combinational" },
                ))
                .child(common::kv("Library ref", "default (fpga-x7)"))
                .into_any_element();
        }
    }
    let total_cells: usize = data.tech_cells.iter().map(|c| c.count).sum();
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child("Mapping summary"),
        )
        .child(common::kv("Library", "default (fpga-x7)"))
        .child(common::kv("Total cells", total_cells.to_string()))
        .child(common::kv("Cell types", data.tech_cells.len().to_string()))
        .child(common::kv(
            "Area total",
            format!(
                "{:.2} u (EST)",
                data.area.as_ref().map(|a| a.area_units).unwrap_or(0.0)
            ),
        ))
        .child(common::kv("Unmapped", data.skipped.len().to_string()))
        .into_any_element()
}
