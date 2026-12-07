//! Simulation Control Center — eksekusi simulasi dengan kontrol terpadu.
//!
use gpui::prelude::*;
use gpui::{div, px, rgb, Context, IntoElement, Window};

use crate::app::MivonApp;
use crate::state::{GuiEvent, GuiState};

pub struct SimulationPanel;

impl SimulationPanel {
    pub fn render(
        _window: &mut Window,
        cx: &mut Context<MivonApp>,
        state: &mut GuiState,
    ) -> impl IntoElement {
        let is_running = state.is_running;
        let max_time = state.max_time;

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0x171717))
            .text_color(rgb(0xe0e0e0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(rgb(0x262626))
                    .child("Simulation Control Center"),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(16.0))
                    .py(px(12.0))
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(8.0))
                            .child(Self::btn("Compile (F7)", GuiEvent::CompileRequested, cx))
                            .child(Self::btn("Run (F5)", GuiEvent::RunRequested, cx))
                            .child(Self::btn("Pause (F8)", GuiEvent::PauseRequested, cx))
                            .child(Self::btn("Stop (F9)", GuiEvent::StopRequested, cx))
                            .child(Self::btn("Restart (F10)", GuiEvent::RestartRequested, cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(8.0))
                            .child("Max time: ")
                            .child(format!("{} ns", max_time))
                            .child(if is_running {
                                "● Berjalan"
                            } else {
                                "○ Siap"
                            })
                            .text_color(if is_running {
                                rgb(0x4ade80)
                            } else {
                                rgb(0x94a3b8)
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(8.0))
                            .child("Cycles: ")
                            .child(format!("{}", state.cycles))
                            .child("Sim time: ")
                            .child(format!("{:.2} ms", state.sim_time_ms)),
                    ),
            )
    }

    fn btn(label: &'static str, event: GuiEvent, cx: &mut Context<MivonApp>) -> gpui::Div {
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .px(px(12.0))
            .py(px(6.0))
            .bg(rgb(0x3a3a3a))
            .text_color(rgb(0xffffff))
            .child(label)
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    let _ = this.tx().send(event.clone());
                    cx.notify();
                }),
            )
    }
}
