//! Statusbar — execution status, event log, diagnostics, resource monitor.

use gpui::prelude::*;
use gpui::{div, rgb, IntoElement};

use crate::state::GuiState;

pub struct StatusbarPanel;

impl StatusbarPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        div()
            .flex()
            .flex_row()
            
            
            .child(format!(
                "Status: {}",
                if state.is_running { "RUNNING" } else { "IDLE" }
            ))
            .child(format!("Diagnostics: {}", state.diagnostics.len()))
            .child(format!("Cycles: {}", state.cycles))
            .child("Event log · Diagnostics · Resource monitor")
    }
}
