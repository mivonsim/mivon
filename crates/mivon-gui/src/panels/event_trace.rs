//! Event Trace — event terurut dengan filter berdasarkan waktu, modul, sinyal,
//! tipe event, perubahan nilai, proses, transaksi, asseration, severity,
//! dan clock domain.

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::{GuiState, TraceEvent};
use crate::theme;
use crate::ui::table;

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
                .bg(theme::bg())
                .text_color(theme::text_dim())
                .child("Tidak ada event trace — jalankan simulasi dulu (F5)");
        }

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
                    .child("Event Trace")
                    .child(div().flex_1().child(format!("Events: {}", events.len()))),
            )
            .child(
                div().px(px(8.0)).py(px(4.0)).child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(4.0))
                        .child("🔍 ")
                        .child(div().flex_1().child(filter.clone()))
                        .text_color(theme::text_muted()),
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
                table::header_row()
                    .child("Time")
                    .child("Component")
                    .child("Event")
                    .child("Value")
                    .child("Type"),
            )
            .child(div().flex().flex_col().children(events.iter().map(|event| {
                table::body_row()
                    .child(format!("{} ns", event.t))
                    .child("Component")
                    .child(event.name.clone())
                    .child(event.value.clone())
                    .child("Change")
            })))
    }
}
