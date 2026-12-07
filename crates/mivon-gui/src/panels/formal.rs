//! Formal Panel — BMC, property checking, connectivity verification.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};

use crate::state::GuiState;

pub struct FormalPanel;

impl FormalPanel {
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
                    .child("Formal Verification")
                    .child(div().flex_1().child(""))
                    .child("BMC · Property · Connectivity"),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(16.0))
                    .py(px(12.0))
                    .child("BMC Depth: N/A")
                    .child("Properties: N/A")
                    .child("Passed: N/A")
                    .child("Failed: N/A")
                    .child("")
                    .child("Formal checks:")
                    .child("• Property verification (ENT-24)")
                    .child("• Connectivity check")
                    .child("• Deadlock detection")
                    .child("• Livelock detection")
                    .child("• Reachability analysis"),
            )
    }
}
