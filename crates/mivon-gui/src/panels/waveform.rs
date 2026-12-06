//! Waveform Viewer — render gelombang signal sebagai bar horizontal dengan time ruler.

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
                    .px(px(8.0))
                    .py(px(2.0))
                    .bg(rgb(0x171717))
                    .text_color(rgb(0x666666))
                    .child(format!("Time ruler: t=0 .. t={} ns (zoom: {}x)", state.trace_t_max, state.wave_zoom))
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
                        "Zoom: {}x | Cursor A: t={} ns | Cursor B: t={} ns | Δ: {} ns | Filter: {}",
                        state.wave_zoom,
                        state.wave_cursor_a,
                        state.wave_cursor_b,
                        state.wave_cursor_b.abs_diff(state.wave_cursor_a),
                        state.trace_filter
                    ))
                    .child(format!(
                        "Trigger: {:?} on {}",
                        state.trigger_mode,
                        state.trigger_signal.as_deref().unwrap_or("-")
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
                    let color = Self::value_color(v);
                    div()
                        .bg(color)
                        .child("")
                        .into_any_element()
                })
            )
    }

    /// Warna berdasarkan nilai signal.
    fn value_color(value: &str) -> gpui::Rgba {
        match value {
            v if v == "1" || v.starts_with('1') => rgb(0x0ea5e9), // High - cyan
            v if v == "0" || v.starts_with('0') => rgb(0x3a3a3a), // Low - dark gray
            v if v.contains('x') || v.contains('X') => rgb(0xf59e0b), // Unknown - amber
            v if v.contains('z') || v.contains('Z') => rgb(0x64748b), // High-Z - slate
            _ => rgb(0x3a3a3a),
        }
    }
}
