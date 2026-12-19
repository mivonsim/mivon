//! 28 — FSM Extraction: daftar FSM, state, dan transisi hasil `extract_fsms`.

use gpui::prelude::*;
use gpui::{div, px, AnyElement, Context, IntoElement};

use crate::app::navigation::PageId;
use crate::app::MivonApp;
use crate::state::{GuiState, SelectedRow};
use crate::theme;
use crate::ui::table;

use super::super::common;
use super::scroll_body;

pub fn render(state: &GuiState, cx: &mut Context<MivonApp>) -> AnyElement {
    if state.design.is_none() {
        return super::no_design(PageId::SynthFsmExtraction);
    }
    let Some(data) = &state.synth_data else {
        return super::no_synth(PageId::SynthFsmExtraction, cx);
    };
    let total_states: usize = data.fsms.iter().map(|f| f.states.len()).sum();
    let total_trans: usize = data.fsms.iter().map(|f| f.transitions.len()).sum();

    let mut body = div().flex().flex_col().gap(px(theme::SP3));
    if data.fsms.is_empty() {
        body = body.child(common::empty_state("Tidak ada FSM terdeteksi"));
    } else {
        for (idx, fsm) in data.fsms.iter().enumerate() {
            let selected = state.selected_row == Some(SelectedRow::SynthFsm(idx));
            let mut header = if selected {
                table::selected_row()
            } else {
                table::body_row()
            };
            header = header.on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.select_row(SelectedRow::SynthFsm(idx));
                    cx.notify();
                }),
            );
            let mut trans_rows = div().flex().flex_col();
            for (from, to) in fsm.transitions.iter().take(80) {
                let selected_t = state.selected_row == Some(SelectedRow::SynthFsm(idx));
                let mut row = if selected_t {
                    table::selected_row()
                } else {
                    table::body_row()
                };
                row = row.on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.select_row(SelectedRow::SynthFsm(idx));
                        cx.notify();
                    }),
                );
                trans_rows = trans_rows.child(
                    row.child(common::col(from.clone(), 110.0))
                        .child(common::col("──▶", 40.0))
                        .child(common::col(to.to_string(), 80.0)),
                );
            }
            let states = fsm
                .states
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            body = body.child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        header
                            .child(common::flex_cell(format!(
                                "{} ({})",
                                fsm.process_name, fsm.state_signal
                            )))
                            .child(common::col(
                                format!("{} state", fsm.states.len()),
                                72.0,
                            ))
                            .child(common::col(
                                format!("{} trans", fsm.transitions.len()),
                                72.0,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .px(px(theme::SP2))
                            .py(px(theme::SP1))
                            .child(
                                div()
                                    .text_color(theme::text_dim())
                                    .text_size(px(theme::FONT_XS))
                                    .child(format!(
                                        "states: {} · encoding {}-bit binary",
                                        states, fsm.state_width
                                    )),
                            )
                            .child(
                                table::header_row()
                                    .child(common::col("From", 110.0))
                                    .child(common::col("", 40.0))
                                    .child(common::col("To", 80.0)),
                            )
                            .child(trans_rows),
                    ),
            );
        }
    }

    common::page(
        PageId::SynthFsmExtraction,
        format!(
            "{} FSM · {} state · {} transisi",
            data.fsms.len(),
            total_states,
            total_trans
        ),
    )
    .child(
        scroll_body("synth-fsm-scroll")
            .py(px(theme::SP3))
            .child(body),
    )
    .into_any_element()
}

pub fn inspector(state: &GuiState) -> AnyElement {
    let Some(data) = &state.synth_data else {
        return div()
            .flex()
            .flex_col()
            .child(common::kv("Status", "belum synth"))
            .into_any_element();
    };
    if let Some(SelectedRow::SynthFsm(idx)) = &state.selected_row {
        if let Some(fsm) = data.fsms.get(*idx) {
            let states = fsm
                .states
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
                .join(", ");
            let outputs = if fsm.outputs.is_empty() {
                "—".to_string()
            } else {
                fsm.outputs
                    .iter()
                    .map(|(sig, kind)| format!("{} ({})", sig, kind))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            return div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(
                    div()
                        .text_color(theme::text())
                        .text_size(px(theme::FONT_SM))
                        .child(format!(
                            "FSM: {} ({})",
                            fsm.process_name, fsm.state_signal
                        )),
                )
                .child(common::kv("State signal", fsm.state_signal.clone()))
                .child(common::kv("States", states))
                .child(common::kv(
                    "Encoding",
                    format!("{}-bit binary", fsm.state_width),
                ))
                .child(common::kv(
                    "Transitions",
                    fsm.transitions.len().to_string(),
                ))
                .child(common::kv("Outputs", outputs))
                .child(common::kv("Unreachable", "—"))
                .into_any_element();
        }
    }
    div()
        .flex()
        .flex_col()
        .gap(px(theme::SP1))
        .child(common::kv("FSMs", data.fsms.len().to_string()))
        .child(common::kv(
            "States",
            data.fsms.iter().map(|f| f.states.len()).sum::<usize>().to_string(),
        ))
        .child(common::kv(
            "Transitions",
            data.fsms
                .iter()
                .map(|f| f.transitions.len())
                .sum::<usize>()
                .to_string(),
        ))
        .into_any_element()
}
