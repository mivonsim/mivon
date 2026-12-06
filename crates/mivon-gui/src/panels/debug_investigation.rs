//! Debug & Investigation Center — failure, anomaly, root cause investigation.

use gpui::prelude::*;
use gpui::{div, rgb, IntoElement};

use crate::state::GuiState;

pub struct DebugInvestigationPanel;

impl DebugInvestigationPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            
            
            .child("Debug & Investigation")
            .child(format!("Breakpoints: {}", state.breakpoints.len()))
            .child(format!("Watchpoints: {}", state.watchpoints.len()))
            .child(format!("Debug events: {}", state.debug_events.len()))
    }
}
