//! FSM Explorer — state graph, state history, transition analysis,
//! illegal transition detection, dead state detection.

use gpui::prelude::*;
use gpui::{div, px, rgb, IntoElement};

use crate::state::{FsmInfo, FsmState, FsmTransition, GuiState};

pub struct FsmPanel;

impl FsmPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let fsm = &state.fsm_info;

        if fsm.states.is_empty() {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .bg(rgb(0x0f0f0f))
                .text_color(rgb(0x888888))
                .child("FSM Explorer")
                .child("Tidak ada data FSM — jalankan simulasi dulu (F5)");
        }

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
                    .child("FSM Explorer")
                    .child(div().flex_1().child(""))
                    .child(format!("FSM: {}", fsm.fsm_name))
                    .child(format!("Current: {}", fsm.current_state))
                    .child(format!("States: {} | Transitions: {}", fsm.total_states, fsm.total_transitions))
                    .child(format!("Illegal: {} | Unreachable: {}", fsm.illegal_transitions, fsm.unreachable_states))
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(4.0))
                    .bg(rgb(0x171717))
                    .text_color(rgb(0x94a3b8))
                    .child(format!("Oscillation: {}", if fsm.oscillation_detected { "DETECTED" } else { "No" }))
                    .child(format!("Current State Dwell: N/A ns"))
            )
            .child(
                div()
                    .flex_1()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_states(&fsm.states))
            )
            .child(
                div()
                    .px(px(8.0))
                    .py(px(4.0))
                    .child(Self::render_transitions(&fsm.transitions))
            )
    }

    fn render_states(states: &[FsmState]) -> impl IntoElement {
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
                    .child("State Name")
                    .child("Initial")
                    .child("Final")
                    .child("Dwell (ns)")
                    .child("Entries")
                    .child("Exits")
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        states.iter().map(|s| {
                            let initial_color = if s.is_initial { rgb(0x4ade80) } else { rgb(0x94a3b8) };
                            let final_color = if s.is_final { rgb(0xef4444) } else { rgb(0x94a3b8) };
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(s.name.clone())
                                .child(if s.is_initial { "Yes" } else { "No" })
                                .text_color(initial_color)
                                .child(if s.is_final { "Yes" } else { "No" })
                                .text_color(final_color)
                                .child(format!("{:.1}", s.dwell_time_ns))
                                .child(format!("{}", s.entry_count))
                                .child(format!("{}", s.exit_count))
                        })
                    ),
            )
    }

    fn render_transitions(transitions: &[FsmTransition]) -> impl IntoElement {
        if transitions.is_empty() {
            return div().child("Tidak ada data transition");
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
                    .child("From")
                    .child("To")
                    .child("Condition")
                    .child("Count")
                    .child("Last (ns)")
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(
                        transitions.iter().map(|t| {
                            div()
                                .flex()
                                .flex_row()
                                .px(px(4.0))
                                .py(px(2.0))
                                .bg(rgb(0x171717))
                                .text_color(rgb(0xe0e0e0))
                                .child(t.from_state.clone())
                                .child(t.to_state.clone())
                                .child(t.condition.clone())
                                .child(format!("{}", t.transition_count))
                                .child(match t.last_transition_ns {
                                    Some(t) => format!("{}", t),
                                    None => "-".to_string(),
                                })
                        })
                    ),
            )
    }
}
