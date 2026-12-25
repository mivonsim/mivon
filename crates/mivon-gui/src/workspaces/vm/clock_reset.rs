//! 42 — Clock & Reset: clock domain dan reset configuration dari RTL.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::{no_design, scroll_body, toolbar};

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let data = &state.vm_data;
    if !data.hardware.has_design {
        return no_design(PageId::VmClockReset);
    }
    let hw = &data.hardware;

    let mut clock_rows = div().flex().flex_col();
    if hw.clocks.is_empty() {
        clock_rows = clock_rows.child(common::empty_state(
            "Tidak ada clock terdeteksi di proses Sequential RTL",
        ));
    } else {
        for c in &hw.clocks {
            let selected = state.selected_row == Some(SelectedRow::VmClock(c.name.clone()));
            let name = c.name.clone();
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::VmClock(name.clone()));
                    cx.notify();
                }),
            );
            clock_rows = clock_rows.child(
                row.child(common::col(c.name.clone(), 120.0))
                    .child(common::col(c.edge.clone(), 72.0))
                    .child(common::col(c.freq.clone(), 80.0))
                    .child(common::col(c.period.clone(), 80.0))
                    .child(common::col(c.source.clone(), 100.0))
                    .child(common::col(c.affected.to_string(), 72.0)),
            );
        }
    }

    let mut reset_rows = div().flex().flex_col();
    if hw.resets.is_empty() {
        reset_rows = reset_rows.child(common::empty_state(
            "Tidak ada reset terdeteksi di proses Sequential RTL",
        ));
    } else {
        for r in &hw.resets {
            let selected = state.selected_row == Some(SelectedRow::VmReset(r.signal.clone()));
            let name = r.signal.clone();
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::VmReset(name.clone()));
                    cx.notify();
                }),
            );
            reset_rows = reset_rows.child(
                row.child(common::col(r.signal.clone(), 120.0))
                    .child(common::col(r.polarity.clone(), 100.0))
                    .child(common::col(if r.async_ { "async" } else { "sync" }, 64.0))
                    .child(common::col(r.asserted.clone(), 80.0))
                    .child(common::col(r.affected.to_string(), 72.0)),
            );
        }
    }

    let freq_note = if state.clock_reset_info.clocks.is_empty() {
        "Frekuensi clock tidak tersedia di MHIR — ditampilkan `—`".to_string()
    } else {
        "Frekuensi/periode clock diisi dari analisis clock-reset (MHz/ns)".to_string()
    };
    common::page(
        PageId::VmClockReset,
        format!("{} clock · {} reset", hw.clocks.len(), hw.resets.len()),
    )
    .child(toolbar(
        freq_note,
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .child(
                div()
                    .text_color(theme::text_muted())
                    .text_size(px(theme::FONT_SM))
                    .child("Clock & Reset"),
            ),
    ))
    .child(
        scroll_body("vm-clock-reset-scroll")
            .gap(px(theme::SP3))
            .py(px(theme::SP3))
            .child(common::card(
                "Clocks",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("Name", 120.0))
                            .child(common::col("Edge", 72.0))
                            .child(common::col("Freq", 80.0))
                            .child(common::col("Period", 80.0))
                            .child(common::col("Source", 100.0))
                            .child(common::col("Affected", 72.0)),
                    )
                    .child(clock_rows),
            ))
            .child(common::card(
                "Resets",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("Name", 120.0))
                            .child(common::col("Polarity", 100.0))
                            .child(common::col("Mode", 64.0))
                            .child(common::col("Asserted", 80.0))
                            .child(common::col("Affected", 72.0)),
                    )
                    .child(reset_rows),
            )),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    let hw = &state.vm_data.hardware;
    if let Some(SelectedRow::VmClock(name)) = &state.selected_row {
        if let Some(c) = hw.clocks.iter().find(|c| &c.name == name) {
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(
                    div()
                        .text_color(theme::text())
                        .text_size(px(theme::FONT_SM))
                        .child(format!("Clock: {}", c.name)),
                )
                .child(common::kv("edge", c.edge.clone()))
                .child(common::kv("freq", c.freq.clone()))
                .child(common::kv("period", c.period.clone()))
                .child(common::kv("source", c.source.clone()))
                .child(common::kv(
                    "hier",
                    c.hier.clone().unwrap_or_else(|| "—".to_string()),
                ))
                .child(common::kv("affected regs", c.affected.to_string()))
                .into_any_element();
        }
    }
    if let Some(SelectedRow::VmReset(name)) = &state.selected_row {
        if let Some(r) = hw.resets.iter().find(|r| &r.signal == name) {
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(
                    div()
                        .text_color(theme::text())
                        .text_size(px(theme::FONT_SM))
                        .child(format!("Reset: {}", r.signal)),
                )
                .child(common::kv("polarity", r.polarity.clone()))
                .child(common::kv("mode", if r.async_ { "async" } else { "sync" }))
                .child(common::kv("asserted", r.asserted.clone()))
                .child(common::kv("affected regs", r.affected.to_string()))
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
                .child("Clock & Reset"),
        )
        .child(common::kv("clocks", hw.clocks.len().to_string()))
        .child(common::kv("resets", hw.resets.len().to_string()))
        .child(common::kv("registers", hw.registers_total.to_string()))
        .into_any_element()
}
