//! Simulation Control Center — eksekusi simulasi dengan kontrol terpadu.
//!
//! Tombol-tombol di sini adalah visual placeholder. Aksi sebenarnya
//! dipicu melalui key binding (F7/F5/F8/F9/F10) yang di-handle oleh
//! `impl gpui::Action` di app.rs.

use gpui::prelude::*;
use gpui::{Context, Window, div, px, rgb, IntoElement};

use crate::app::MivonApp;
use crate::state::GuiState;

pub struct SimulationPanel;

impl SimulationPanel {
    pub fn render(
        _window: &mut Window,
        _cx: &mut Context<MivonApp>,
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
                    .child("Simulation Control Center")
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
                            .child(Self::btn("Compile (F7)"))
                            .child(Self::btn("Run (F5)"))
                            .child(Self::btn("Pause (F8)"))
                            .child(Self::btn("Stop"))
                            .child(Self::btn("Restart (F10)"))
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(8.0))
                            .child("Max time: ")
                            .child(format!("{} ns", max_time))
                            .child(if is_running { "● Berjalan" } else { "○ Siap" })
                            .text_color(if is_running { rgb(0x4ade80) } else { rgb(0x94a3b8) })
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(8.0))
                            .child("Cycles: ")
                            .child(format!("{}", state.cycles))
                            .child("Sim time: ")
                            .child(format!("{:.2} ms", state.sim_time_ms))
                    )
            )
    }

    fn btn(label: &'static str) -> impl IntoElement {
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
    }
}
