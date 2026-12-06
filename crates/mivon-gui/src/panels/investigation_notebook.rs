//! Investigation Notebook — catatan investigasi untuk failure dan anomaly.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};

use crate::state::GuiState;

pub struct InvestigationNotebook;

impl InvestigationNotebook {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let _ = state;

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0x171717))
            .text_color(rgb(0xe0e0e0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(rgb(0x262626))
                    .child("Investigation Notebook")
                    .child(div().flex_1().child(""))
                    .child("INV-0001 · Investigating · Major")
            )
            .child(
                div()
                    .flex_1()
                    .px(px(16.0))
                    .py(px(12.0))
                    .child("Title: Interconnect response latency anomaly")
                    .child("Status: Investigating")
                    .child("Severity: Major")
                    .child("Subsystem: Interconnect")
                    .child("Simulation run: RUN-00182")
                    .child("")
                    .child("Observation:")
                    .child("Response latency exceeds baseline in 3.4% of transactions under high contention.")
                    .child("")
                    .child("Evidence:")
                    .child("- Transaction T-8812")
                    .child("- Waveform bookmark W-102")
                    .child("- Event trace E-5402")
                    .child("- Performance profile P-31")
                    .child("")
                    .child("Hypothesis:")
                    .child("Arbitration queue starvation under concurrent DMA.")
                    .child("")
                    .child("Experiments:")
                    .child("- Baseline seed 18")
                    .child("- Stress seed 9211")
                    .child("- DMA disabled comparison")
                    .child("")
                    .child("Conclusion:")
                    .child("Unconfirmed")
            )
    }
}
