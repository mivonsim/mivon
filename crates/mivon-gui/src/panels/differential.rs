//! Differential Analysis — bandingkan run A vs run B.

use gpui::prelude::*;
use gpui::{div, rgb, IntoElement};

use crate::state::GuiState;

pub struct DifferentialPanel;

impl DifferentialPanel {
    pub fn render(_state: &GuiState) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            
            
            .child("Differential Analysis")
            .child("Compare mode: Run A (baseline) vs Run B (candidate)")
    }
}
