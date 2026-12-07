//! Source editor panel — tampilan read-only untuk file sumber RTL aktif.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};
use std::path::Path;

pub struct SourceEditorPanel;

impl SourceEditorPanel {
    pub fn render(
        active_source: Option<&Path>,
        source_text: Option<&str>,
        source_error: Option<&str>,
    ) -> impl IntoElement {
        let title = active_source
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "No source".to_string());

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .bg(rgb(0x0f172a))
            .text_color(rgb(0xe2e8f0))
            .child(
                div()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(rgb(0x151b2b))
                    .child(title),
            )
            .child(if let Some(error) = source_error {
                div()
                    .px(px(12.0))
                    .py(px(10.0))
                    .text_color(rgb(0xf87171))
                    .child(error.to_string())
                    .into_any_element()
            } else if let Some(text) = source_text {
                div()
                    .id("source-editor-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .px(px(12.0))
                    .py(px(8.0))
                    .child(text.to_string())
                    .into_any_element()
            } else {
                div()
                    .px(px(12.0))
                    .py(px(10.0))
                    .text_color(rgb(0x94a3b8))
                    .child("Select a source file to view its contents.")
                    .into_any_element()
            })
    }
}
