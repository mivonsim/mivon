//! Event Trace — event terurut dengan filter berdasarkan waktu, modul, sinyal,
//! tipe event, perubahan nilai, proses, transaksi, asseration, severity,
//! dan clock domain.

use gpui::prelude::*;
use gpui::{AnyElement, div, px, rgb, IntoElement};

use crate::state::{GuiState, TraceEvent};

pub struct EventTracePanel;

impl EventTracePanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let filter = &state.trace_filter;
        let events: Vec<&TraceEvent> = if filter.is_empty() {
            state.events.iter().collect()
        } else {
            state
                .events
                .iter()
                .filter(|e| e.name.to_lowercase().contains(&filter.to_lowercase()))
                .collect()
        };

        if events.is_empty() {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .bg(rgb(0x0f0f0f))
                .text_color(rgb(0x888888))
                .child("Tidak ada event trace — jalankan simulasi dulu (F5)");
        }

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
                    .child("Event Trace")
                    .child(div().flex_1().child(format!("Events: {}", events.len()))),
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(4.0))
                            .child("🔍 ")
                            .child(div().flex_1().child(filter.clone()))
                            .text_color(rgb(0x94a3b8)),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_event_table(&events)),
            )
    }

    fn render_event_table(events: &[&TraceEvent]) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(4.0))
                    .py(px(2.0))
                    .bg(rgb(0x1a1a1a))
                    .text_color(rgb(0x666666))
                    .child("Time")
                    .child("Component")
                    .child("Event")
                    .child("Value")
                    .child("Type")
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        events.iter().map(|event| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(format!("{} ns", event.t))
                                .child("Component")
                                .child(format!("{}", event.name))
                                .child(format!("{}", event.value))
                                .child("Change")
                        })
                    ),
            )
    }
}
