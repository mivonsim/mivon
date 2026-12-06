//! Reports — laporan teknis, audit, export hasil.

use gpui::prelude::*;
use gpui::{div, rgb, IntoElement};

use crate::state::GuiState;

pub struct ReportsPanel;

impl ReportsPanel {
    pub fn render(_state: &GuiState) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            
            
            .child("Reports")
            .child(
                "Report types: Simulation, Verification, Failure Investigation, Performance, Regression, Design Health",
            )
    }
}
