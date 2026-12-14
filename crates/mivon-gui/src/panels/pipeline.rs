//! Pipeline Panel — compile pipeline stages, timing per phase.

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::GuiState;
use crate::theme;

pub struct PipelinePanel;

impl PipelinePanel {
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
