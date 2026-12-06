//! Coverage & Metrics — coverage breakdown dan statistik.

use gpui::prelude::*;
use gpui::{div, rgb, IntoElement};

use crate::state::GuiState;

pub struct CoveragePanel;

impl CoveragePanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            
            
            .child("Coverage & Metrics")
            .child(format!(
                "Line coverage: {} / {}",
                state.coverage.line_hits, state.coverage.line_items
            ))
            .child(format!(
                "Branch: {:.1}%",
                state.coverage.branch_percent
            ))
    }
}
