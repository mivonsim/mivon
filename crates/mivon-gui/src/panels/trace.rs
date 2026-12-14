//! Trace & Data — event trace nyata dari transisi waveform simulasi.

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::GuiState;
use crate::{theme, ui};

pub struct TracePanel;

impl TracePanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let body = if state.events.is_empty() {
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_SM))
                .child("Tidak ada event trace — jalankan simulasi (F5)")
                .into_any_element()
        } else {
            let rows = state.events.iter().take(1000).map(|event| {
                div()
                    .flex()
                    .flex_row()
                    .gap(px(theme::SP2))
                    .px(px(4.0))
                    .py(px(1.0))
                    .text_size(px(theme::FONT_SM))
                    .hover(|style| style.bg(theme::row_hover()))
                    .child(
                        div()
                            .w(px(80.0))
                            .text_color(theme::text_dim())
                            .child(format!("{} ns", event.t)),
                    )
                    .child(
                        div()
                            .w(px(180.0))
                            .text_color(theme::accent())
                            .truncate()
                            .child(event.name.clone()),
                    )
                    .child(
                        div()
                            .text_color(theme::text())
                            .truncate()
                            .child(event.value.clone()),
                    )
            });

            div()
                .id("trace-scroll")
                .flex()
                .flex_col()
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll()
                .children(rows)
                .into_any_element()
        };

        ui::panel(
            "Trace & Data",
            Some(format!("{} events", state.events.len())),
            body,
        )
    }
}
