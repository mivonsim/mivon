//! 15 — Event Inspector: pemeriksaan event scheduling dari trace perubahan
//! sinyal.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow, TraceEvent};
use crate::theme;
use crate::ui::table;

use super::super::common;

const MAX_ROWS: usize = 150;

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let filter = state.trace_filter.to_lowercase();
    let filtered: Vec<&TraceEvent> = state
        .events
        .iter()
        .filter(|e| {
            filter.is_empty()
                || e.name.to_lowercase().contains(&filter)
                || e.value.to_lowercase().contains(&filter)
        })
        .collect();
    let total = filtered.len();
    let visible: Vec<&TraceEvent> = filtered.into_iter().take(MAX_ROWS).collect();

    let mut rows = div().flex().flex_col();
    if visible.is_empty() {
        rows = rows.child(common::empty_state(if state.events.is_empty() {
            "Tidak ada event — jalankan simulasi (F5)"
        } else {
            "Tidak ada event cocok filter"
        }));
    } else {
        for (idx, ev) in visible.iter().enumerate() {
            let selected = state.selected_row == Some(SelectedRow::Event(idx));
            let t = ev.t;
            let mut row = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            row = row.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::Event(idx));
                    let s = this.state_mut();
                    s.wave_cursor = t;
                    cx.notify();
                }),
            );
            rows = rows.child(
                row.child(common::col(ev.t.to_string(), 80.0))
                    .child(common::col(ev.name.clone(), 160.0))
                    .child(common::col(format!("{}b", ev.width), 44.0))
                    .child(common::flex_cell(ev.value.clone())),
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
                    .child(format!("… {} event lainnya", total - visible.len())),
            );
        }
    }

    common::page(
        PageId::SimEventInspector,
        format!("{} event · {} ditampilkan", total, visible.len()),
    )
    .child(
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(0.0))
            .id("events-scroll")
            .overflow_y_scroll()
            .px(px(theme::SP3))
            .child(
                table::header_row()
                    .child(common::col("T(ns)", 80.0))
                    .child(common::col("Signal", 160.0))
                    .child(common::col("W", 44.0))
                    .child(common::flex_cell("Value")),
            )
            .child(rows),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    if let Some(SelectedRow::Event(idx)) = &state.selected_row {
        if let Some(ev) = state.events.get(*idx) {
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(common::kv("Time", format!("{} ns", ev.t)))
                .child(common::kv("Signal", ev.name.clone()))
                .child(common::kv("Width", format!("{} bit", ev.width)))
                .child(common::kv("New value", ev.value.clone()))
                .into_any_element();
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("Events", state.events.len().to_string()))
        .child(common::kv(
            "Current time",
            format!("{} ns", state.wave_cursor),
        ))
        .into_any_element()
}
