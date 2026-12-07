//! Compact live signal-value monitor for the active RTL simulation.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};

use crate::state::GuiState;

pub struct SignalMonitorPanel;

impl SignalMonitorPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .w(px(300.0))
            .min_h(px(0.0))
            .bg(rgb(0x111827))
            .text_color(rgb(0xe2e8f0))
            .child(
                div()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(rgb(0x151b2b))
                    .child(format!("Signal Monitor · {}", state.signals.len())),
            )
            .child(if state.signals.is_empty() {
                div()
                    .px(px(12.0))
                    .py(px(10.0))
                    .text_color(rgb(0x94a3b8))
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
                            .border_color(rgb(0x263244))
                            .child(signal.name.clone())
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .text_color(rgb(0x60a5fa))
                                    .child(format!("{}b · ", signal.width))
                                    .child(signal.value.clone())
                                    .child(
                                        div()
                                            .flex_1()
                                            .text_color(rgb(0x64748b))
                                            .child(signal.kind.clone()),
                                    ),
                            )
                            .into_any_element()
                    }))
                    .into_any_element()
            })
    }
}
