//! Synthesis Panel — SYN check, utilization, timing, area report.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};

use crate::state::GuiState;

pub struct SynthesisPanel;

impl SynthesisPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let _ = state;

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0x0f0f0f))
            .text_color(rgb(0xe0e0e0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(rgb(0x262626))
                    .child("Synthesis")
                    .child(div().flex_1().child(""))
                    .child("SYN Check · Utilization · Timing · Area"),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(16.0))
                    .py(px(12.0))
                    .child("SYN Check: Not run")
                    .child("Utilization: N/A")
                    .child("Timing: N/A ns")
                    .child("Area: N/A mm²")
                    .child("")
                    .child("SYN-1: Combinational logic check")
                    .child("SYN-2: Sequential logic check")
                    .child("SYN-3: Clock domain check")
                    .child("SYN-4: Reset domain check")
                    .child("SYN-5: FSM check")
                    .child("SYN-6: Memory check")
                    .child("SYN-7: IO check")
                    .child("SYN-8: Power check")
                    .child("SYN-9: Formal equivalence check"),
            )
    }
}
