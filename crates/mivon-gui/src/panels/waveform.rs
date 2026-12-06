//! Waveform Viewer — render gelombang signal sebagai bar horizontal.

use gpui::prelude::*;
use gpui::{AnyElement, div, px, rgb, IntoElement};

use crate::state::GuiState;

pub struct WaveformPanel;

impl WaveformPanel {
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
                    .child(format!("Waveform Analysis ({} signal)", state.waveform.len()))
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_signal_rows(state))
            )
            .child(
                div()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(rgb(0x262626))
                    .text_color(rgb(0x94a3b8))
                    .child(format!(
                        "Zoom: {}x | Cursor: t={} ns | Filter: {}",
                        state.wave_zoom, state.wave_cursor, state.trace_filter
                    ))
            )
    }

    fn render_signal_rows(state: &GuiState) -> impl IntoElement {
        let signals: Vec<_> = state.waveform.iter().take(20).collect();
        if signals.is_empty() {
            return div()
                .text_color(rgb(0x888888))
                .child("Tidak ada waveform — jalankan simulasi dulu (F5)");
        }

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
                    .child("Signal")
                    .child(div().flex_1().child("Trace"))
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        signals.iter().map(|s| {
                            Self::render_signal_row(s).into_any_element()
                        })
                    )
            )
    }

    fn render_signal_row(signal: &crate::state::WaveformSignal) -> impl IntoElement {
        div()
            .flex()
            .flex_row()
            .px(px(4.0))
            .py(px(2.0))
            .bg(rgb(0x171717))
            .text_color(rgb(0xe0e0e0))
            .child(
                div()
                    .child(signal.name.clone())
                    .text_color(rgb(0x0ea5e9))
            )
            .child(
                div()
                    .flex_1()
                    .child(Self::render_trace(signal))
            )
    }

    fn render_trace(signal: &crate::state::WaveformSignal) -> impl IntoElement {
        if signal.trace.is_empty() {
            return div().child("no data");
        }

        div()
            .flex()
            .flex_row()
            .children(
                signal.trace.iter().enumerate().map(|(i, (t, v))| {
                    let is_high = v == "1" || v.starts_with("1");
                    let color = if is_high { rgb(0x0ea5e9) } else { rgb(0x3a3a3a) };
                    div()
                        .bg(color)
                        .child("")
                        .into_any_element()
                })
            )
    }
}
