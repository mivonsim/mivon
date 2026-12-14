//! Compact live signal-value monitor for the active RTL simulation.

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::GuiState;
use crate::theme;

pub struct SignalMonitorPanel;

impl SignalMonitorPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .w(px(300.0))
            .min_h(px(0.0))
            .bg(theme::bg())
            .text_color(theme::text())
            .child(
                div()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(theme::card())
                    .child(format!("Signal Monitor · {}", state.signals.len())),
            )
            .child(if state.signals.is_empty() {
                div()
                    .px(px(12.0))
                    .py(px(10.0))
                    .text_color(theme::text_muted())
                    .child(if state.design.is_some() {
                        "Run simulation to inspect signal values."
                    } else {
                        "Compile and run the RTL project to populate signals."
                    })
                    .into_any_element()
            } else {
                div()
                    .id("signal-monitor-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .children(state.signals.iter().map(|signal| {
                        div()
                            .flex()
                            .flex_col()
                            .px(px(10.0))
                            .py(px(6.0))
                            .border_b_1()
                            .border_color(theme::border())
                            .hover(|style| style.bg(theme::row_hover()))
                            .child(signal.name.clone())
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .text_color(theme::accent())
                                    .child(format!("{}b · ", signal.width))
                                    .child(signal.value.clone())
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_color(theme::text_dim())
                                            .child(signal.kind.clone()),
                                    ),
                            )
                            .into_any_element()
                    }))
                    .into_any_element()
            })
    }
}
