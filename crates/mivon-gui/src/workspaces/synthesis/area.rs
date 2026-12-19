//! 32 — Area Analysis: estimasi area (unit area, label EST).

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::GuiState;
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::{run_button, scroll_body};

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    if state.design.is_none() {
        return super::no_design(PageId::SynthAreaAnalysis);
    }
    let Some(data) = &state.synth_data else {
        return super::no_synth(PageId::SynthAreaAnalysis, cx);
    };
    let Some(area) = &data.area else {
        return super::no_synth(PageId::SynthAreaAnalysis, cx);
    };
    let total = area.area_units.max(1e-9);
    let logic_cells = area.lut + area.carry4 + area.buf + area.other;
    let logic_share = area.logic_units / total * 100.0;
    let seq_share = area.seq_units / total * 100.0;

    let category = |name: &str, cells: usize, units: f64, share: f64| -> gpui::Div {
        table::body_row()
            .child(common::flex_cell(name.to_string()))
            .child(common::col(cells.to_string(), 72.0))
            .child(common::col(format!("{:.2} u", units), 88.0))
            .child(common::col(format!("{:.0}%", share), 64.0))
    };

    let mut type_rows = div().flex().flex_col();
    for cell in &data.tech_cells {
        type_rows = type_rows.child(
            table::body_row()
                .child(common::flex_cell(cell.name.clone()))
                .child(common::col(cell.count.to_string(), 72.0))
                .child(common::col(format!("{:.2} u", cell.area_units), 88.0))
                .child(common::col(
                    if cell.sequential { "seq" } else { "comb" },
                    56.0,
                )),
        );
    }

    common::page(
        PageId::SynthAreaAnalysis,
        format!("Mode EST · total {:.2} u", area.area_units),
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
                    .px(px(theme::SP1))
                    .rounded_lg()
                    .border_1()
                    .border_color(theme::border())
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child("Mode: EST"),
            )
            .child(
                div()
                    .text_color(theme::text_muted())
                    .text_size(px(theme::FONT_SM))
                    .child(format!("Total: {:.2} u", area.area_units)),
            ),
    )
    .child(
        scroll_body("synth-area-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card(
                "Breakdown",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::flex_cell("Category"))
                            .child(common::col("Cells", 72.0))
                            .child(common::col("Area", 88.0))
                            .child(common::col("Share", 64.0)),
                    )
                    .child(category(
                        "Logic",
                        logic_cells,
                        area.logic_units,
                        logic_share,
                    ))
                    .child(category("Sequential", area.ff, area.seq_units, seq_share))
                    .child(category(
                        "Total",
                        logic_cells + area.ff,
                        area.area_units,
                        100.0,
                    )),
            ))
            .child(common::card(
                "By cell type",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::flex_cell("Cell type"))
                            .child(common::col("Count", 72.0))
                            .child(common::col("Area", 88.0))
                            .child(common::col("Kind", 56.0)),
                    )
                    .child(type_rows),
            ))
            .child(common::card(
                "By module",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SP1))
                    .child(common::kv(
                        "u_top (flat netlist)",
                        format!("{:.2} u", area.area_units),
                    ))
                    .child(
                        div()
                            .text_color(theme::text_dim())
                            .text_size(px(theme::FONT_XS))
                            .child(
                                "Netlist hasil technology mapping bersifat flat (belum hierarkis) \
                                 — breakdown per module belum tersedia.",
                            ),
                    ),
            ))
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(
                        "Model EST: LUT6=1.0, CARRY4=2.0/slice, FF=0.5/bit, BUF=0.1, lain=0.25. \
                         Bukan angka sign-off library (LIB).",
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
    let Some(area) = &data.area else {
        return div()
            .flex()
            .flex_col()
            .child(common::kv("Area", "—"))
            .into_any_element();
    };
    let total = area.area_units.max(1e-9);
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child("Area estimate"),
        )
        .child(common::kv("LUT6", area.lut.to_string()))
        .child(common::kv("CARRY4", area.carry4.to_string()))
        .child(common::kv("FF bits", area.ff.to_string()))
        .child(common::kv("Buffer", area.buf.to_string()))
        .child(common::kv("Other", area.other.to_string()))
        .child(common::kv(
            "Logic",
            format!(
                "{:.2} u ({:.0}%)",
                area.logic_units,
                area.logic_units / total * 100.0
            ),
        ))
        .child(common::kv(
            "Sequential",
            format!(
                "{:.2} u ({:.0}%)",
                area.seq_units,
                area.seq_units / total * 100.0
            ),
        ))
        .child(common::kv(
            "Total",
            format!("{:.2} u (EST)", area.area_units),
        ))
        .into_any_element()
}
