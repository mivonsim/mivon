//! Debugger Panel — breakpoint, watchpoint, step, reverse debug.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};

use crate::state::GuiState;

pub struct DebuggerPanel;

impl DebuggerPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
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
                    .child("Debugger")
                    .child(div().flex_1().child(""))
                    .child(format!("Breakpoints: {}", state.breakpoints.len()))
                    .child(format!("Watchpoints: {}", state.watchpoints.len()))
            )
            .child(
                div()
                    .flex_1()
                    .px(px(16.0))
                    .py(px(12.0))
                    .child("Debug Controls:")
                    .child("• Step Over · Step Into · Step Out")
                    .child("• Run to Cursor · Run to Breakpoint")
                    .child("• Pause · Resume · Stop")
                    .child("")
                    .child("Breakpoints:")
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .children(
                                state.breakpoints.iter().map(|bp| {
                                    div()
                                        .flex()
                                        .flex_row()
                                        .px(px(4.0))
                                        .py(px(2.0))
                                        .bg(rgb(0x171717))
                                        .text_color(rgb(0xef4444))
                                        .child(format!("• {}", bp))
                                })
                            )
                    )
                    .child("")
                    .child("Watchpoints:")
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .children(
                                state.watchpoints.iter().map(|wp| {
                                    div()
                                        .flex()
                                        .flex_row()
                                        .px(px(4.0))
                                        .py(px(2.0))
                                        .bg(rgb(0x171717))
                                        .text_color(rgb(0xf59e0b))
                                        .child(format!("• {}", wp))
                                })
                            )
                    )
            )
    }
}
