//! Overview Dashboard — status keseluruhan desain dan simulation run.

use gpui::prelude::*;
use gpui::{div, rgb, IntoElement};

use crate::state::GuiState;

pub struct OverviewPanel;

impl OverviewPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            
            
            .child(
                div()
                    .flex()
                    .flex_row()
                    
                    
                    
                    .child(format!("Simulation time: {} ns", state.cycles))
                    .child(format!("Fatal/Error: 0 / {}", state.diagnostics.len()))
                    .child(format!(
                        "Assertions: {} / {}",
                        state.assertions.len(),
                        state.assertions.len()
                    ))
                    .child(format!("Active investigation: {} findings", state.debug_events.len()))
            )
            .child(
                div()
                    
                    
                    .child("Overview: belum ada simulasi yang dijalankan. Gunakan Simulation Control Center untuk memulai.")
            )
    }
}
