//! 33 — Power Analysis: belum ada model daya di backend (tampilan jujur `—`).

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::GuiState;
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::scroll_body;

pub fn render(state: &GuiState, _cx: &mut Context<MivonApp>) -> AnyElement {
    if state.design.is_none() {
        return super::no_design(PageId::SynthPowerAnalysis);
    }
    let sim_activity = if state.waveform.is_empty() {
        "— (belum ada simulasi)"
    } else {
        "simulasi tersedia, tetapi model daya belum ada"
    };
    common::page(PageId::SynthPowerAnalysis, "Mode — · data belum tersedia")
        .child(
            scroll_body("synth-power-scroll")
                .gap(px(theme::SP3))
                .py(px(theme::SP3))
                .child(common::card(
                    "Power estimate",
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            table::header_row()
                                .child(common::flex_cell("Component"))
                                .child(common::col("Power", 100.0))
                                .child(common::col("Share", 72.0)),
                        )
                        .child(
                            table::body_row()
                                .child(common::flex_cell("Switching"))
                                .child(common::col("—", 100.0))
                                .child(common::col("—", 72.0)),
                        )
                        .child(
                            table::body_row()
                                .child(common::flex_cell("Leakage"))
                                .child(common::col("—", 100.0))
                                .child(common::col("—", 72.0)),
                        )
                        .child(
                            table::body_row()
                                .child(common::flex_cell("Clock"))
                                .child(common::col("—", 100.0))
                                .child(common::col("—", 72.0)),
                        )
                        .child(
                            table::body_row()
                                .child(common::flex_cell("Total"))
                                .child(common::col("—", 100.0))
                                .child(common::col("—", 72.0)),
                        ),
                ))
                .child(
                    common::card(
                        "Status",
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(theme::SP1))
                            .child(common::kv("Mode", "—"))
                            .child(common::kv("Activity source", sim_activity))
                            .child(common::kv("Switching", "—"))
                            .child(common::kv("Leakage", "—"))
                            .child(common::kv("Total", "—"))
                            .child(
                                div()
                                    .text_color(theme::text_dim())
                                    .text_size(px(theme::FONT_XS))
                                    .child(
                                        "Belum ada model daya (switching/leakage/clock) di backend \
                                         mivon-timing/mivon-tech — nilai ditampilkan `—` agar tidak \
                                         menampilkan estimasi palsu.",
                                    ),
                            ),
                    ),
                ),
        )
        .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    let _ = state;
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child("Power estimate"),
        )
        .child(common::kv("Switching", "—"))
        .child(common::kv("Leakage", "—"))
        .child(common::kv("Clock", "—"))
        .child(common::kv("Total", "— (EST)"))
        .child(common::kv("Activity source", "—"))
        .into_any_element()
}
