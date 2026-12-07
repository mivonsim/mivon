//! Pipeline Panel — compile pipeline stages, timing per phase.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};

use crate::state::GuiState;

pub struct PipelinePanel;

impl PipelinePanel {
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
                    .child("Pipeline")
                    .child(div().flex_1().child(""))
                    .child("Compile Pipeline Stages"),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(16.0))
                    .py(px(12.0))
                    .child("Pipeline stages:")
                    .child("• Preprocessor (`` `ifdef / `define )")
                    .child("• Lexer (tokenization)")
                    .child("• Parser (Pratt-style operator precedence)")
                    .child("• Elaborator (AST → IR)")
                    .child("• Simulation engine")
                    .child("")
                    .child("Pipeline timing per stage (ms):")
                    .child("• Preprocess: N/A")
                    .child("• Lex: N/A")
                    .child("• Parse: N/A")
                    .child("• Elaborate: N/A")
                    .child("• Total: N/A"),
            )
    }
}
