//! Benchmark Panel — monitor performa benchmark: compile speed, throughput, peak RSS.

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::GuiState;
use crate::theme;

pub struct BenchmarkPanel;

impl BenchmarkPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let _ = state;

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme::bg())
            .text_color(theme::text())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(theme::border())
                    .child("Benchmark")
                    .child(div().flex_1().child(""))
                    .child("Performance Monitor"),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(16.0))
                    .py(px(12.0))
                    .child("Compile Speed: N/A ms")
                    .child("Throughput: N/A signals/sec")
                    .child("Peak RSS: N/A MB")
                    .child("Cache Hit Rate: N/A %")
                    .child("")
                    .child("Benchmark suites:")
                    .child("• Compile benchmark")
                    .child("• Simulation throughput")
                    .child("• Memory allocation")
                    .child("• Waveform rendering"),
            )
    }
}
