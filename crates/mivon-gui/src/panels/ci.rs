//! CI Panel — CI/CD pipeline status, regression results.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};

use crate::state::GuiState;

pub struct CiPanel;

impl CiPanel {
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
                    .child("CI / CD")
                    .child(div().flex_1().child(""))
                    .child("Pipeline Status"),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(16.0))
                    .py(px(12.0))
                    .child("CI Status: Not configured")
                    .child("Last Build: N/A")
                    .child("Last Test: N/A")
                    .child("Coverage: N/A %")
                    .child("")
                    .child("CI Pipeline:")
                    .child("• Compile check")
                    .child("• Unit tests")
                    .child("• Regression suite")
                    .child("• Formal verification")
                    .child("• Coverage report")
                    .child("• Artifact publishing"),
            )
    }
}
