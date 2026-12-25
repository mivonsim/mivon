//! 12 — Waveform: viewer waveform digital (zoom, cursor A/B, nilai sinyal).

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow, WaveformSignal};
use crate::theme;
use crate::ui::table;

use super::super::common;

const MAX_SIGNAL_ROWS: usize = 24;

fn mini_trace(signal: &WaveformSignal, start: u64, end: u64, width: usize) -> String {
    let span = end.saturating_sub(start).max(1);
    let cells = 32usize;
    let mut out = String::new();
    let mut prev = String::new();
    for i in 0..cells {
        let t = start + (span as u128 * i as u128 / cells as u128) as u64;
        let v = common::value_at(&signal.trace, t);
        if width <= 1 {
            out.push(match v {
                "1" => '█',
                "0" => '▁',
                _ => '·',
            });
        } else if v == prev {
            out.push('═');
        } else {
            out.push('█');
        }
        prev = v.to_string();
    }
    out
}

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let filter = state.trace_filter.to_lowercase();
    let filtered: Vec<&WaveformSignal> = state
        .waveform
        .iter()
        .filter(|s| filter.is_empty() || s.name.to_lowercase().contains(&filter))
        .collect();
    let total = filtered.len();
    let visible: Vec<&WaveformSignal> = filtered.into_iter().take(MAX_SIGNAL_ROWS).collect();

    let t_min = state.wave_cursor_a.min(state.wave_cursor_b);
    let t_max = state.wave_cursor_b.max(state.wave_cursor_a).max(t_min + 1);
    let cursor = state.wave_cursor;

    let mut rows = div().flex().flex_col();
    if visible.is_empty() {
        rows = rows.child(common::empty_state(if state.waveform.is_empty() {
            "Tidak ada waveform — jalankan simulasi (F5)"
        } else {
            "Tidak ada signal cocok filter"
        }));
    } else {
        for sig in &visible {
            let selected = state.selected_row == Some(SelectedRow::Signal(sig.name.clone()));
            let name = sig.name.clone();
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::Signal(name.clone()));
                    cx.notify();
                }),
            );
            let current = common::value_at(&sig.trace, cursor);
            let trace = mini_trace(sig, t_min, t_max, sig.width);
            rows = rows.child(
                row.child(common::col(sig.name.clone(), 150.0))
                    .child(common::col(format!("{}b", sig.width), 40.0))
                    .child(common::col(trace, 230.0))
                    .child(common::col(
                        if current.is_empty() { "—" } else { current },
                        70.0,
                    ))
                    .child(common::col(sig.trace.len().to_string(), 60.0)),
            );
        }
        if total > visible.len() {
            rows = rows.child(
                div()
                    .flex_shrink_0()
                    .px(px(theme::SP2))
                    .py(px(2.0))
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(format!(
                        "… {} signal lainnya (filter: {})",
                        total - visible.len(),
                        if state.trace_filter.is_empty() {
                            "semua"
                        } else {
                            state.trace_filter.as_str()
                        }
                    )),
            );
        }
    }

    let zoom = state.wave_zoom;
    let zoom_out = state.wave_zoom;

    common::page(
        PageId::SimWaveform,
        format!(
            "{} signal · t=0..{} ns · zoom {:.1}x",
            state.waveform.len(),
            state.trace_t_max,
            zoom
        ),
    )
    .child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP2))
            .flex_shrink_0()
            .px(px(theme::SP3))
            .py(px(theme::SP2))
            .child(toolbar_btn("Zoom −", cx, move |s| {
                s.wave_zoom = (s.wave_zoom / 1.5).max(1.0);
            }))
            .child(toolbar_btn("Zoom +", cx, move |s| {
                s.wave_zoom = (s.wave_zoom * 1.5).min(100.0);
            }))
            .child(toolbar_btn("Pan ◀", cx, move |s| {
                let step = (s.trace_t_max / 20).max(1);
                s.wave_cursor_a = s.wave_cursor_a.saturating_sub(step);
                s.wave_cursor_b = s.wave_cursor_b.saturating_sub(step);
            }))
            .child(toolbar_btn("Pan ▶", cx, move |s| {
                let step = (s.trace_t_max / 20).max(1);
                s.wave_cursor_a = s.wave_cursor_a.saturating_add(step);
                s.wave_cursor_b = s.wave_cursor_b.saturating_add(step);
            }))
            .child(toolbar_btn("Set A", cx, move |s| {
                s.wave_cursor_a = s.wave_cursor;
            }))
            .child(toolbar_btn("Set B", cx, move |s| {
                s.wave_cursor_b = s.wave_cursor;
            }))
            .child(toolbar_btn("Export CSV", cx, move |s| {
                crate::app_cmds::trigger_export_waveform(s);
            }))
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(format!(
                        "Cursor A: {} ns · B: {} ns · Δ {} ns · visible {} ns",
                        state.wave_cursor_a,
                        state.wave_cursor_b,
                        state.wave_cursor_b.abs_diff(state.wave_cursor_a),
                        state.trace_t_max as f32 / zoom_out
                    )),
            ),
    )
    .child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .id("waveform-scroll")
            .overflow_y_scroll()
            .px(px(theme::SP3))
            .child(
                table::header_row()
                    .child(common::col("Signal", 150.0))
                    .child(common::col("W", 40.0))
                    .child(common::col("Trace", 230.0))
                    .child(common::col("Value", 70.0))
                    .child(common::col("Trans", 60.0)),
            )
            .child(rows),
    )
    .into_any_element()
}

fn toolbar_btn(
    label: &'static str,
    cx: &mut Context<MivonApp>,
    f: impl Fn(&mut GuiState) + 'static,
) -> gpui::Div {
    div()
        .flex_shrink_0()
        .px(px(theme::SP2))
        .py(px(3.0))
        .rounded_lg()
        .bg(theme::card())
        .border_1()
        .border_color(theme::border())
        .hover(|style| style.bg(theme::row_hover()))
        .text_color(theme::text())
        .text_size(px(theme::FONT_XS))
        .child(label)
        .on_mouse_down(
            gpui::MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                f(this.state_mut());
                cx.notify();
            }),
        )
}

pub fn inspector(state: &GuiState) -> AnyElement {
    if let Some(SelectedRow::Signal(name)) = &state.selected_row {
        if let Some(sig) = state.waveform.iter().find(|s| &s.name == name) {
            let a = common::value_at(&sig.trace, state.wave_cursor_a);
            let b = common::value_at(&sig.trace, state.wave_cursor_b);
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(common::kv("Signal", sig.name.clone()))
                .child(common::kv("Width", format!("{} bit", sig.width)))
                .child(common::kv("Transitions", sig.trace.len().to_string()))
                .child(common::kv("Value @A", if a.is_empty() { "—" } else { a }))
                .child(common::kv("Value @B", if b.is_empty() { "—" } else { b }))
                .child(common::kv(
                    "Cursor A/B",
                    format!("{} / {} ns", state.wave_cursor_a, state.wave_cursor_b),
                ))
                .into_any_element();
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv(
            "Waveform signals",
            state.waveform.len().to_string(),
        ))
        .child(common::kv("t max", format!("{} ns", state.trace_t_max)))
        .child(common::kv("Zoom", format!("{:.1}x", state.wave_zoom)))
        .into_any_element()
}
