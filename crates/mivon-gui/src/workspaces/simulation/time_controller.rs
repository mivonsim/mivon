//! 14 — Time Controller: timeline, timestamp, time precision, checkpoint.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::GuiState;
use crate::theme;

use super::super::common;

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let t_max = state.trace_t_max.max(1);
    let cur = state.wave_cursor.min(t_max);
    let times = common::event_times(&state.waveform);
    let precision = state
        .design
        .as_ref()
        .and_then(|d| d.timescale.clone())
        .map(|(a, b)| format!("{} / {}", a, b))
        .unwrap_or_else(|| "— (belum ada timescale)".to_string());

    // Timeline bar: 40 sel, posisi kursor ditandai ●.
    let cells = 40usize;
    let pos = ((cur as u128 * cells as u128) / t_max as u128) as usize;
    let mut bar = String::new();
    for i in 0..cells {
        if i == pos.min(cells - 1) {
            bar.push('●');
        } else if i % 10 == 0 {
            bar.push('┼');
        } else {
            bar.push('─');
        }
    }

    let checkpoints: Vec<u64> = (0..=10).map(|i| t_max * i / 10).collect();
    let mut cp_row = div().flex().flex_row().items_center().gap(px(theme::SP1));
    for cp in checkpoints {
        let label = format!("{}", cp);
        cp_row = cp_row.child(
            div()
                .flex_shrink_0()
                .px(px(theme::SP2))
                .py(px(2.0))
                .rounded_lg()
                .bg(theme::card())
                .border_1()
                .border_color(theme::border())
                .hover(|style| style.bg(theme::row_hover()))
                .text_color(theme::text_muted())
                .text_size(px(theme::FONT_XS))
                .child(label)
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        let s = this.state_mut();
                        s.wave_cursor = cp;
                        s.wave_cursor_a = cp;
                        if s.wave_cursor_b < cp {
                            s.wave_cursor_b = cp;
                        }
                        cx.notify();
                    }),
                ),
        );
    }

    common::page(
        PageId::SimTimeController,
        format!("current {} ns · precision {}", cur, precision),
    )
    .child(
        div()
            .flex()
            .flex_col()
            .gap(px(theme::SP3))
            .p(px(theme::SP3))
            .child(common::card(
                "Timeline",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SP2))
                    .child(
                        div()
                            .text_color(theme::text())
                            .text_size(px(theme::FONT_LG))
                            .child(format!("{} ns", cur)),
                    )
                    .child(common::mono(format!("0 {}", bar)))
                    .child(common::kv("Range", format!("0 .. {} ns", t_max)))
                    .child(common::kv(
                        "Cursor A / B",
                        format!(
                            "{} / {} ns (Δ {} ns)",
                            state.wave_cursor_a,
                            state.wave_cursor_b,
                            state.wave_cursor_b.abs_diff(state.wave_cursor_a)
                        ),
                    ))
                    .child(common::kv("Time precision", precision.clone()))
                    .child(common::kv(
                        "Transitions",
                        format!("{} waktu unik", times.len()),
                    )),
            ))
            .child(common::card(
                "Navigate",
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(theme::SP1))
                    .child(time_btn("⏮ Start", cx, move |s| {
                        s.wave_cursor = 0;
                        s.wave_cursor_a = 0;
                    }))
                    .child(time_btn("◀ Prev", cx, move |s| {
                        let times = common::event_times(&s.waveform);
                        if let Some(t) = times.iter().rev().find(|t| **t < s.wave_cursor) {
                            s.wave_cursor = *t;
                        }
                    }))
                    .child(time_btn("Next ▶", cx, move |s| {
                        let times = common::event_times(&s.waveform);
                        if let Some(t) = times.iter().find(|t| **t > s.wave_cursor) {
                            s.wave_cursor = *t;
                        }
                    }))
                    .child(time_btn("End ⏭", cx, move |s| {
                        let max = s.trace_t_max;
                        s.wave_cursor = max;
                    }))
                    .child(time_btn("Set A", cx, move |s| {
                        s.wave_cursor_a = s.wave_cursor;
                    }))
                    .child(time_btn("Set B", cx, move |s| {
                        s.wave_cursor_b = s.wave_cursor;
                    })),
            ))
            .child(common::card("Checkpoints (derived 0..t_max)", cp_row)),
    )
    .into_any_element()
}

fn time_btn(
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
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Current", format!("{} ns", state.wave_cursor)))
        .child(common::kv(
            "Cursor A",
            format!("{} ns", state.wave_cursor_a),
        ))
        .child(common::kv(
            "Cursor B",
            format!("{} ns", state.wave_cursor_b),
        ))
        .child(common::kv("t max", format!("{} ns", state.trace_t_max)))
        .child(common::kv(
            "Precision",
            state
                .design
                .as_ref()
                .and_then(|d| d.timescale.clone())
                .map(|(a, b)| format!("{} / {}", a, b))
                .unwrap_or_else(|| "—".to_string()),
        ))
        .into_any_element()
}
