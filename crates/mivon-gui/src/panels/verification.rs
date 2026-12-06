//! Verification Center — assertion, checker, test result, coverage.

use gpui::prelude::*;
use gpui::{div, rgb, IntoElement};

use crate::state::GuiState;

pub struct VerificationPanel;

impl VerificationPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let pass: u64 = state.assertions.iter().map(|a| a.pass).sum();
        let fail: u64 = state.assertions.iter().map(|a| a.fail).sum();
        div()
            .flex()
            .flex_col()
            
            
            .child("Verification Center")
            .child(format!("Assertions: {pass} pass, {fail} fail"))
    }
}
