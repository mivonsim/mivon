//! Waveform Viewer — render gelombang signal dengan zoom, cursor A/B,
//! trigger navigation, search transitions, dan bus decoder.

use gpui::prelude::*;
use gpui::{AnyElement, div, px, rgb, IntoElement};

use crate::state::{GuiState, TriggerMode};

pub struct WaveformPanel;

impl WaveformPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let signals: Vec<_> = state.waveform.iter().take(20).collect();
        let zoom = state.wave_zoom;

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
                    .child(format!("Waveform Analysis ({} signal)", signals.len()))
                    .child(div().flex_1().child(""))
                    .child(format!("Zoom: {}x", state.wave_zoom))
                    .child("Controls: Zoom In/Out · Cursor A/B · Trigger Nav · Search Transitions")
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(2.0))
                    .bg(rgb(0x171717))
                    .text_color(rgb(0x666666))
                    .child(format!(
                        "Time ruler: t=0 .. t={} ns | Zoom: {}x | Visible window: {} ns",
                        state.trace_t_max,
                        state.wave_zoom,
                        state.trace_t_max as f32 / state.wave_zoom
                    ))
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_signal_rows(state, &signals, zoom))
            )
            .child(
                div()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(rgb(0x262626))
                    .text_color(rgb(0x94a3b8))
                    .child(format!(
                        "Zoom: {}x | Cursor A: t={} ns | Cursor B: t={} ns | Δ: {} ns",
                        state.wave_zoom,
                        state.wave_cursor_a,
                        state.wave_cursor_b,
                        state.wave_cursor_b.abs_diff(state.wave_cursor_a)
                    ))
                    .child(format!(" | Filter: {}", state.trace_filter))
                    .child(format!(
                        " | Trigger: {:?} on {}",
                        state.trigger_mode,
                        state.trigger_signal.as_deref().unwrap_or("-")
                    ))
            )
    }

    fn render_signal_rows(
        state: &GuiState,
        signals: &[&crate::state::WaveformSignal],
        zoom: f32,
    ) -> impl IntoElement {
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
                    .child("Value")
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        signals.iter().map(|s| {
                            Self::render_signal_row(s, zoom, state)
                        })
                    )
            )
    }

    fn render_signal_row(
        signal: &crate::state::WaveformSignal,
        zoom: f32,
        state: &GuiState,
    ) -> impl IntoElement {
        // Calculate visible trace based on zoom and cursor position
        let visible_start = state.wave_cursor_a;
        let visible_end = state.wave_cursor_b.max(state.wave_cursor_a + 1);
        let visible_trace: Vec<&(u64, String)> = signal
            .trace
            .iter()
            .filter(|(t, _)| *t >= visible_start && *t <= visible_end)
            .collect();

        let current_value = visible_trace.last().map(|(_, v)| v.as_str()).unwrap_or("0");
        let bus_value = Self::decode_bus_value(current_value, signal.width);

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
                    .child(Self::render_trace_zoomed(&visible_trace, zoom, state))
            )
            .child(
                div()
                    .px(px(4.0))
                    .child(bus_value)
                    .text_color(rgb(0x4ade80))
            )
    }

    fn render_trace_zoomed(
        trace: &[&(u64, String)],
        zoom: f32,
        state: &GuiState,
    ) -> impl IntoElement {
        if trace.is_empty() {
            return div().child("no data in view");
        }

        div()
            .flex()
            .flex_row()
            .children(
                trace.iter().enumerate().map(|(i, (t, v))| {
                    let color = Self::value_color(v);
                    let is_cursor_a = *t == state.wave_cursor_a;
                    let is_cursor_b = *t == state.wave_cursor_b;
                    let is_trigger = state.trigger_signal.as_ref().map_or(false, |sig| {
                        // Simple heuristic: mark transitions near cursor as trigger candidates
                        *t >= state.wave_cursor_a && *t <= state.wave_cursor_b
                    });

                    div()
                        .bg(color)
                        .child("")
                })
            )
    }

    /// Decode bus value based on width.
    fn decode_bus_value(value: &str, width: usize) -> String {
        if value.is_empty() {
            return "0".to_string();
        }

        // Try to parse as binary
        let clean: String = value.chars().filter(|c| *c == '0' || *c == '1').collect();
        if !clean.is_empty() {
            if let Ok(val) = u64::from_str_radix(&clean, 2) {
                return format!(
                    "Bin: {} | Dec: {} | Hex: 0x{:X}",
                    clean,
                    val,
                    val
                );
            }
        }

        // Try to parse as decimal
        if let Ok(val) = value.parse::<u64>() {
            return format!("Dec: {} | Hex: 0x{:X} | Bin: {:0width$b}", val, val, val, width = width);
        }

        // Try to parse as hex
        let hex_clean: String = value.chars().filter(|c| c.is_ascii_hexdigit()).collect();
        if !hex_clean.is_empty() {
            if let Ok(val) = u64::from_str_radix(&hex_clean, 16) {
                return format!("Hex: 0x{:X} | Dec: {} | Bin: {:0width$b}", val, val, val, width = width);
            }
        }

        value.to_string()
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
