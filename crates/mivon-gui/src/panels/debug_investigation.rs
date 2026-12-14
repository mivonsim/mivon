//! Debug & Investigation Center — status runtime debug dari data nyata.

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::GuiState;
use crate::{theme, ui};

pub struct DebugInvestigationPanel;

impl DebugInvestigationPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let top = state
            .design
            .as_ref()
            .map(|d| d.top.name.to_string())
            .unwrap_or_else(|| "-".to_string());
        let run_state = if state.is_paused {
            "PAUSED"
        } else if state.is_running {
            "RUNNING"
        } else {
            "IDLE"
        };

        let body = div()
            .flex()
            .flex_col()
            .gap(px(theme::SP1))
            .child(ui::stat_row("Top module", top))
            .child(ui::stat_row("State", run_state))
            .child(ui::stat_row("Cycles", state.cycles.to_string()))
            .child(ui::stat_row(
                "Sim time",
                format!("{:.2} ms", state.sim_time_ms),
            ))
            .child(ui::stat_row(
                "Breakpoints",
                state.breakpoints.len().to_string(),
            ))
            .child(ui::stat_row(
                "Watchpoints",
                state.watchpoints.len().to_string(),
            ))
            .child(ui::stat_row(
                "Debug events",
                state.debug_events.len().to_string(),
            ));

        ui::panel(
            "Debug & Investigation",
            Some("runtime state".to_string()),
            body,
        )
    }
}
