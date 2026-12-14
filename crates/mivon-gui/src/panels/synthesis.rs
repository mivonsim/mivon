//! Synthesis Panel — menampilkan laporan sintesis nyata (`state.synth_report`).

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::GuiState;
use crate::{theme, ui};

pub struct SynthesisPanel;

impl SynthesisPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let body = match &state.synth_report {
            Some(rep) => div()
                .id("synth-scroll")
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .gap(px(theme::SP2))
                .overflow_y_scroll()
                .child(ui::stat_row("Status", if rep.ok { "OK" } else { "FAIL" }))
                .child(block("SYN Check", &rep.syn_check))
                .child(block("Utilization", &rep.util))
                .child(block("FSM", &rep.fsm))
                .child(block("Timing", &rep.timing))
                .child(block("Area", &rep.area))
                .into_any_element(),
            None => div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_SM))
                .child("Belum dijalankan — compile lalu jalankan sintesis.")
                .into_any_element(),
        };

        ui::panel(
            "Synthesis",
            Some("SYN check · utilization · timing".to_string()),
            body,
        )
    }
}

fn block(title: &str, text: &str) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_XS))
                .child(title.to_string()),
        )
        .child(
            div()
                .text_color(theme::text())
                .text_size(px(theme::FONT_SM))
                .child(text.to_string()),
        )
}
