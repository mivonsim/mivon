//! 30 — Netlist Viewer: visualisasi gate-level netlist (schematic/tabel).

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::{filter_box, scroll_body};

const MAX_CELLS: usize = 150;
const MAX_SCHEMATIC: usize = 40;
const MAX_NETS: usize = 60;

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    if state.design.is_none() {
        return super::no_design(PageId::SynthNetlistViewer);
    }
    let Some(data) = &state.synth_data else {
        return super::no_synth(PageId::SynthNetlistViewer, cx);
    };
    if data.netlist_cells.is_empty() {
        return common::page(PageId::SynthNetlistViewer, "netlist kosong")
            .child(common::empty_state("Belum ada netlist — jalankan sintesis (F6)"))
            .into_any_element();
    }

    let filter = state.synth_filter.to_lowercase();
    let matched: Vec<&crate::state::NetlistCellRow> = data
        .netlist_cells
        .iter()
        .filter(|c| {
            filter.is_empty()
                || c.name.to_lowercase().contains(&filter)
                || c.kind.to_lowercase().contains(&filter)
                || c.inputs.iter().any(|n| n.to_lowercase().contains(&filter))
                || c.outputs.iter().any(|n| n.to_lowercase().contains(&filter))
        })
        .collect();
    let total = matched.len();

    let mode_label = if state.netlist_schematic {
        "Layout: Schematic"
    } else {
        "Layout: Table"
    };
    let schematic_mode = state.netlist_schematic;

    let mut cells_view = div().flex().flex_col();
    if matched.is_empty() {
        cells_view = cells_view.child(common::empty_state("Tidak ada sel cocok filter"));
    } else if schematic_mode {
        for cell in matched.iter().take(MAX_SCHEMATIC) {
            let selected =
                state.selected_row == Some(SelectedRow::NetlistCell(cell.name.clone()));
            let name = cell.name.clone();
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::NetlistCell(name.clone()));
                    cx.notify();
                }),
            );
            let crit = if cell.on_critical { " *CRIT" } else { "" };
            cells_view = cells_view.child(
                row.child(common::mono(format!(
                    "{} ──▶ [{} {} w{}] ──▶ {}{}",
                    cell.inputs.join(", "),
                    cell.name,
                    cell.kind,
                    cell.width,
                    cell.outputs.join(", "),
                    crit
                ))),
            );
        }
        if total > MAX_SCHEMATIC {
            cells_view = cells_view.child(
                div()
                    .flex_shrink_0()
                    .px(px(theme::SP2))
                    .py(px(2.0))
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(format!("… {} sel lainnya (pakai mode Table)", total - MAX_SCHEMATIC)),
            );
        }
    } else {
        let visible = total.min(MAX_CELLS);
        for cell in matched.iter().take(visible) {
            let selected =
                state.selected_row == Some(SelectedRow::NetlistCell(cell.name.clone()));
            let name = cell.name.clone();
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::NetlistCell(name.clone()));
                    cx.notify();
                }),
            );
            cells_view = cells_view.child(
                row.child(common::col(cell.name.clone(), 110.0))
                    .child(common::col(cell.kind.clone(), 72.0))
                    .child(common::col(cell.width.to_string(), 40.0))
                    .child(common::flex_cell(cell.inputs.join(", ")))
                    .child(common::flex_cell(cell.outputs.join(", ")))
                    .child(common::col(cell.depth.to_string(), 48.0))
                    .child(common::col(
                        format!("{:.2}ns", cell.delay_ns),
                        72.0,
                    ))
                    .child(common::col(
                        if cell.on_critical { "yes" } else { "—" },
                        44.0,
                    )),
            );
        }
        if total > visible {
            cells_view = cells_view.child(
                div()
                    .flex_shrink_0()
                    .px(px(theme::SP2))
                    .py(px(2.0))
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(format!("… {} sel lainnya", total - visible)),
            );
        }
    }

    let mut net_rows = div().flex().flex_col();
    for net in data.netlist_nets.iter().take(MAX_NETS) {
        let flags = if net.is_clock {
            "clk"
        } else if net.is_reset {
            "rst"
        } else if net.is_io {
            "io"
        } else {
            "—"
        };
        net_rows = net_rows.child(
            table::body_row()
                .child(common::col(net.name.clone(), 150.0))
                .child(common::col(net.width.to_string(), 40.0))
                .child(common::flex_cell(net.driver.clone()))
                .child(common::col(net.loads.to_string(), 48.0))
                .child(common::col(flags, 44.0)),
        );
    }
    if data.netlist_nets.len() > MAX_NETS {
        net_rows = net_rows.child(
            div()
                .flex_shrink_0()
                .px(px(theme::SP2))
                .py(px(2.0))
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_XS))
                .child(format!(
                    "… {} net lainnya",
                    data.netlist_nets.len() - MAX_NETS
                )),
        );
    }

    common::page(
        PageId::SynthNetlistViewer,
        format!(
            "{} sel · {} net · depth {}",
            data.netlist_cells.len(),
            data.netlist_nets.len(),
            data.max_depth
        ),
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
            .child(filter_box(&state.synth_filter))
            .child(
                div()
                    .flex_shrink_0()
                    .px(px(theme::SP2))
                    .py(px(4.0))
                    .rounded_lg()
                    .bg(theme::card())
                    .border_1()
                    .border_color(theme::border())
                    .hover(|style| style.bg(theme::row_hover()))
                    .text_color(theme::text())
                    .text_size(px(theme::FONT_XS))
                    .child(mode_label)
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            let state = this.state_mut();
                            state.netlist_schematic = !state.netlist_schematic;
                            cx.notify();
                        }),
                    ),
            ),
    )
    .child(
        scroll_body("synth-netlist-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card(
                "Cells",
                div()
                    .flex()
                    .flex_col()
                    .child(if schematic_mode {
                        table::header_row().child(common::flex_cell(
                            "Schematic (inputs ──▶ [cell] ──▶ outputs)",
                        ))
                    } else {
                        table::header_row()
                            .child(common::col("Cell", 110.0))
                            .child(common::col("Type", 72.0))
                            .child(common::col("W", 40.0))
                            .child(common::flex_cell("Inputs"))
                            .child(common::flex_cell("Outputs"))
                            .child(common::col("Depth", 48.0))
                            .child(common::col("Delay", 72.0))
                            .child(common::col("Crit", 44.0))
                    })
                    .child(cells_view),
            ))
            .child(common::card(
                "Nets",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("Net", 150.0))
                            .child(common::col("W", 40.0))
                            .child(common::flex_cell("Driver"))
                            .child(common::col("Loads", 48.0))
                            .child(common::col("Flags", 44.0)),
                    )
                    .child(net_rows),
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
    if let Some(SelectedRow::NetlistCell(name)) = &state.selected_row {
        if let Some(cell) = data.netlist_cells.iter().find(|c| &c.name == name) {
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
                .child(common::kv("Type", cell.kind.clone()))
                .child(common::kv("Width", cell.width.to_string()))
                .child(common::kv("Library ref", "default (fpga-x7)"))
                .child(common::kv("Inputs", cell.inputs.join(", ")))
                .child(common::kv("Outputs", cell.outputs.join(", ")))
                .child(common::kv(
                    "Fan-in / fan-out",
                    format!("{} / {}", cell.fan_in, cell.fan_out),
                ))
                .child(common::kv("Logic depth", cell.depth.to_string()))
                .child(common::kv(
                    "Cell delay",
                    if cell.delay_ns <= 0.0 {
                        "—".to_string()
                    } else {
                        format!("{:.2} ns (EST)", cell.delay_ns)
                    },
                ))
                .child(common::kv(
                    "Critical path",
                    if cell.on_critical { "yes" } else { "no" },
                ))
                .into_any_element();
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Cells", data.netlist_cells.len().to_string()))
        .child(common::kv("Nets", data.netlist_nets.len().to_string()))
        .child(common::kv("Ports", data.port_count.to_string()))
        .child(common::kv("Max depth", data.max_depth.to_string()))
        .child(common::kv(
            "DAG",
            if data.dag_ok { "ok" } else { "violation" },
        ))
        .child(common::kv(
            "Critical cells",
            data.netlist_cells
                .iter()
                .filter(|c| c.on_critical)
                .count()
                .to_string(),
        ))
        .into_any_element()
}
