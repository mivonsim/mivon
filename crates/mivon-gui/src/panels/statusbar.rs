//! Statusbar — execution status, event log, diagnostics, resource monitor,
//! dan shared investigation context sinkron lintas panel.

use gpui::prelude::*;
use gpui::{div, rgb, IntoElement};

use crate::state::GuiState;

pub struct StatusbarPanel;

impl StatusbarPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        div()
            .flex()
            .flex_row()
            .bg(rgb(0x171717))
            .text_color(rgb(0xe0e0e0))
            .child(format!(
                "Status: {}",
                if state.is_running { "RUNNING" } else { "IDLE" }
            ))
            .child(format!("Diagnostics: {}", state.diagnostics.len()))
            .child(format!("Cycles: {}", state.cycles))
            .child("Shared Context:")
            .child(format!(
                "Run: {}",
                state.active_run.as_deref().unwrap_or("-")
            ))
            .child(format!("Time: {} ns", state.active_time))
            .child(format!(
                "Instance: {}",
                state.selected_instance.as_deref().unwrap_or("-")
            ))
            .child(format!(
                "Signal: {}",
                state.selected_signal.as_deref().unwrap_or("-")
            ))
            .child("Event log · Diagnostics · Resource monitor")
    }
}
