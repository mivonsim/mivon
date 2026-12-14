//! Simulation Control Center — eksekusi simulasi dengan kontrol terpadu.

use gpui::prelude::*;
use gpui::{div, px, Context, IntoElement, Window};

use crate::app::MivonApp;
use crate::state::{GuiEvent, GuiState};
use crate::{theme, ui};

pub struct SimulationPanel;

impl SimulationPanel {
    pub fn render(
        _window: &mut Window,
        cx: &mut Context<MivonApp>,
        state: &mut GuiState,
    ) -> impl IntoElement {
        let is_running = state.is_running;
        let is_paused = state.is_paused;
        let max_time = state.max_time;
        let state_label = if is_paused {
            "PAUSED"
        } else if is_running {
            "RUNNING"
        } else {
            "IDLE"
        };

        let controls = div()
            .flex()
            .flex_row()
            .gap(px(theme::SP2))
            .child(Self::btn("Compile", "F7", GuiEvent::CompileRequested, cx))
            .child(Self::btn("Run", "F5", GuiEvent::RunRequested, cx))
            .child(Self::btn("Pause", "F8", GuiEvent::PauseRequested, cx))
            .child(Self::btn("Stop", "F9", GuiEvent::StopRequested, cx))
            .child(Self::btn("Restart", "F10", GuiEvent::RestartRequested, cx));

        let stats = div()
            .flex()
            .flex_col()
            .gap(px(theme::SP1))
            .child(ui::stat_row("State", state_label))
            .child(ui::stat_row("Max time", format!("{} ns", max_time)))
            .child(ui::stat_row("Cycles", state.cycles.to_string()))
            .child(ui::stat_row(
                "Sim time",
                format!("{:.2} ms", state.sim_time_ms),
            ))
            .child(ui::stat_row("Signals", state.signals.len().to_string()));

        ui::panel(
            "Simulation Control Center",
            Some(state_label.to_string()),
            div()
                .flex()
                .flex_col()
                .gap(px(theme::SP3))
                .child(controls)
                .child(stats),
        )
    }

    fn btn(
        label: &'static str,
        key: &'static str,
        event: GuiEvent,
        cx: &mut Context<MivonApp>,
    ) -> gpui::Div {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP1))
            .px(px(theme::SP3))
            .py(px(5.0))
            .rounded_lg()
            .bg(theme::card())
            .border_1()
            .border_color(theme::border())
            .child(
                div()
                    .text_color(theme::text())
                    .text_size(px(theme::FONT_SM))
                    .child(label),
            )
            .child(
                div()
                    .text_color(theme::text_dim())
                    .text_size(px(theme::FONT_XS))
                    .child(key),
            )
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    let _ = this.tx().send(event.clone());
                    cx.notify();
                }),
            )
    }
}
