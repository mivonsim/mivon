//! Trace & Data — event trace, transaction, state data.

use gpui::prelude::*;
use gpui::{div, rgb, IntoElement};

use crate::state::GuiState;

pub struct TracePanel;

impl TracePanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            
            
            .child("Trace & Data")
            .child(format!("Events: {}", state.debug_events.len()))
    }
}
