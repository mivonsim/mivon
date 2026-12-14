//! Statusbar — status eksekusi, sesi, dan konteks investigasi lintas panel.
//!
//! Semua nilai berasal dari state nyata: project, top module, siklus, waktu
//! simulasi, status LSP, dan jumlah diagnostik.

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::GuiState;
use crate::theme;
use crate::ui;

pub struct StatusbarPanel;

impl StatusbarPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let state_label = if state.is_paused {
            "PAUSED"
        } else if state.is_running {
            "RUNNING"
        } else {
            "IDLE"
        };
        let state_color = if state.is_paused {
            theme::warn()
        } else if state.is_running {
            theme::success()
        } else {
            theme::text_muted()
        };
        let top = state
            .design
            .as_ref()
            .map(|d| d.top.name.to_string())
            .unwrap_or_else(|| "-".to_string());
        let project = if state.project_name.is_empty() {
            "-"
        } else {
            state.project_name.as_str()
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(theme::SP3))
            .px(px(theme::SP3))
            .py(px(4.0))
            .bg(theme::surface())
            .border_t_1()
            .border_color(theme::border())
            .overflow_hidden()
            .text_color(theme::text_muted())
            .text_size(px(theme::FONT_XS))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(theme::SP1))
                    .child(ui::status_dot(state.is_running || state.is_paused))
                    .child(div().text_color(state_color).child(state_label)),
            )
            .child(divider())
            .child(format!("Project: {}", project))
            .child(format!("Top: {}", top))
            .child(format!("Diagnostics: {}", state.diagnostics.len()))
            .child(divider())
            .child(format!("Cycles: {}", state.cycles))
            .child(format!("Sim: {:.2} ms", state.sim_time_ms))
            .child(divider())
            .child(format!("Signals: {}", state.signals.len()))
            .child(format!(
                "LSP: {}",
                if state.lsp_connected {
                    "connected"
                } else {
                    "offline"
                }
            ))
            .child(div().flex_1())
            .child("Mivon Workbench")
    }
}

fn divider() -> impl IntoElement {
    div().w(px(1.0)).h(px(12.0)).bg(theme::border())
}
