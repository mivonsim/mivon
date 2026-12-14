//! FSM Explorer — state graph, state history, transition analysis,
//! illegal transition detection, dead state detection.

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::{FsmState, FsmTransition, GuiState};
use crate::theme;
use crate::ui::table;

pub struct FsmPanel;

impl FsmPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let fsm = &state.fsm_info;

        if fsm.states.is_empty() {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .bg(theme::bg())
                .text_color(theme::text_dim())
                .child("FSM Explorer")
                .child("Tidak ada data FSM — jalankan simulasi dulu (F5)");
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
                    .child("FSM Explorer")
                    .child(div().flex_1().child(""))
                    .child(format!(
                        "FSM: {}  ·  Current: {}  ·  States: {} / Transitions: {}  ·  Illegal: {}  ·  Unreachable: {}",
                        fsm.fsm_name,
                        fsm.current_state,
                        fsm.total_states,
                        fsm.total_transitions,
                        fsm.illegal_transitions,
                        fsm.unreachable_states
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(4.0))
                    .bg(theme::surface())
                    .text_color(theme::text_muted())
                    .child(format!(
                        "Oscillation: {}",
                        if fsm.oscillation_detected {
                            "DETECTED"
                        } else {
                            "No"
                        }
                    ))
                    .child("Current State Dwell: N/A ns"),
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_states(&fsm.states)),
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_transitions(&fsm.transitions)),
            )
    }

    fn render_states(states: &[FsmState]) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .child(
                table::header_row()
                    .child("State Name")
                    .child("Initial")
                    .child("Final")
                    .child("Dwell (ns)")
                    .child("Entries")
                    .child("Exits"),
            )
            .child(div().flex().flex_col().children(states.iter().map(|s| {
                let initial_color = if s.is_initial {
                    theme::success()
                } else {
                    theme::text_muted()
                };
                let final_color = if s.is_final {
                    theme::danger()
                } else {
                    theme::text_muted()
                };
                table::body_row()
                    .child(s.name.clone())
                    .child(if s.is_initial { "Yes" } else { "No" })
                    .text_color(initial_color)
                    .child(if s.is_final { "Yes" } else { "No" })
                    .text_color(final_color)
                    .child(format!("{:.1}", s.dwell_time_ns))
                    .child(format!("{}", s.entry_count))
                    .child(format!("{}", s.exit_count))
            })))
    }

    fn render_transitions(transitions: &[FsmTransition]) -> impl IntoElement {
        if transitions.is_empty() {
            return div().child("Tidak ada data transition");
        }

        div()
            .flex()
            .flex_col()
            .child(
                table::header_row()
                    .child("From")
                    .child("To")
                    .child("Condition")
                    .child("Count")
                    .child("Last (ns)"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(transitions.iter().map(|t| {
                        table::body_row()
                            .child(t.from_state.clone())
                            .child(t.to_state.clone())
                            .child(t.condition.clone())
                            .child(format!("{}", t.transition_count))
                            .child(match t.last_transition_ns {
                                Some(t) => format!("{}", t),
                                None => "-".to_string(),
                            })
                    })),
            )
    }
}
