//! 10 — Run Control: start, stop, pause, resume, restart + mode eksekusi.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiEvent, GuiState};
use crate::theme;
use crate::ui::table;

use super::super::common;

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    let state_label = if state.is_paused {
        "PAUSED"
    } else if state.is_running {
        "RUNNING"
    } else {
        "IDLE"
    };

    let modes: [(&str, bool, &str); 6] = [
        ("Run all", true, "sampai max_time / selesai"),
        ("Run until", false, "belum didukung backend"),
        ("Run for duration", false, "belum didukung backend"),
        ("Single-step event", false, "belum didukung backend"),
        ("Run to breakpoint", true, "breakpoint & watchpoint engine"),
        ("Restart from checkpoint", false, "belum didukung backend"),
    ];

    let mut mode_rows = div().flex().flex_col();
    for (name, supported, note) in modes {
        mode_rows = mode_rows.child(
            table::body_row()
                .child(common::col(if supported { "●" } else { "○" }, 24.0))
                .child(common::col(name, 190.0))
                .child(common::col(if supported { "didukung" } else { "—" }, 90.0))
                .child(common::flex_cell(note)),
        );
    }

    let mut bp_col = div().flex().flex_col().gap(px(1.0));
    for bp in &state.breakpoints {
        bp_col = bp_col.child(common::mono(format!("☑ {}", bp)));
    }
    for wp in &state.watchpoints {
        wp_col_append(&mut bp_col, wp);
    }
    if state.breakpoints.is_empty() && state.watchpoints.is_empty() {
        bp_col = bp_col.child(
            div()
                .text_color(theme::text_dim())
                .text_size(px(theme::FONT_SM))
                .child("Belum ada breakpoint/watchpoint"),
        );
    }

    common::page(
        PageId::SimRunControl,
        format!("{} · max_time {} ns", state_label, state.max_time),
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
            .child(common::action_button(
                "Run",
                "F5",
                GuiEvent::RunRequested,
                cx,
            ))
            .child(common::action_button(
                "Pause",
                "F8",
                GuiEvent::PauseRequested,
                cx,
            ))
            .child(common::action_button(
                "Stop",
                "F9",
                GuiEvent::StopRequested,
                cx,
            ))
            .child(common::action_button(
                "Restart",
                "F10",
                GuiEvent::RestartRequested,
                cx,
            )),
    )
    .child(
        div()
            .flex()
            .flex_col()
            .gap(px(theme::SP3))
            .p(px(theme::SP3))
            .child(common::card(
                "Execution mode",
                div()
                    .flex()
                    .flex_col()
                    .child(
                        table::header_row()
                            .child(common::col("", 24.0))
                            .child(common::col("Mode", 190.0))
                            .child(common::col("Status", 90.0))
                            .child(common::flex_cell("Keterangan")),
                    )
                    .child(mode_rows),
            ))
            .child(common::card(
                "Breakpoints & watchpoints",
                div()
                    .flex()
                    .flex_col()
                    .gap(px(theme::SP2))
                    .child(common::kv(
                        "Breakpoints",
                        state.breakpoints.len().to_string(),
                    ))
                    .child(common::kv(
                        "Watchpoints",
                        state.watchpoints.len().to_string(),
                    ))
                    .child(bp_col),
            )),
    )
    .into_any_element()
}

fn wp_col_append(col: &mut gpui::Div, wp: &str) {
    let child = common::mono(format!("◉ watch {}", wp));
    *col = std::mem::replace(col, div()).child(child);
}

pub fn inspector(state: &GuiState) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv(
            "State",
            if state.is_paused {
                "paused"
            } else if state.is_running {
                "running"
            } else {
                "idle"
            },
        ))
        .child(common::kv("Max time", format!("{} ns", state.max_time)))
        .child(common::kv(
            "Breakpoints",
            state.breakpoints.len().to_string(),
        ))
        .child(common::kv(
            "Watchpoints",
            state.watchpoints.len().to_string(),
        ))
        .child(common::kv("Debug mode", state.debug_mode.to_string()))
        .into_any_element()
}
