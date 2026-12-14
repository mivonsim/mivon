//! Overview Dashboard — status desain dan simulasi dari data nyata.

use gpui::prelude::*;
use gpui::{div, px, IntoElement};

use crate::state::GuiState;
use crate::{theme, ui};

pub struct OverviewPanel;

impl OverviewPanel {
    pub fn render(state: &GuiState) -> impl IntoElement {
        let modules = state
            .compile_info
            .as_ref()
            .map(|c| c.modules.len())
            .unwrap_or(0);
        let packages = state
            .compile_info
            .as_ref()
            .map(|c| c.packages.len())
            .unwrap_or(0);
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

        let design = ui::panel(
            "Design",
            Some(format!("{} modules", modules)),
            div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(ui::stat_row("Top module", top))
                .child(ui::stat_row("Modules", modules.to_string()))
                .child(ui::stat_row("Packages", packages.to_string())),
        );

        let simulation = ui::panel(
            "Simulation",
            Some(run_state.to_string()),
            div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(ui::stat_row("State", run_state))
                .child(ui::stat_row("Cycles", state.cycles.to_string()))
                .child(ui::stat_row(
                    "Sim time",
                    format!("{:.2} ms", state.sim_time_ms),
                ))
                .child(ui::stat_row("Signals", state.signals.len().to_string())),
        );

        let health = ui::panel(
            "Health",
            Some("diagnostics".to_string()),
            div()
                .flex()
                .flex_col()
                .gap(px(theme::SP1))
                .child(ui::stat_row(
                    "Diagnostics",
                    state.diagnostics.len().to_string(),
                ))
                .child(ui::stat_row(
                    "Assertions",
                    state.assertions.len().to_string(),
                ))
                .child(ui::stat_row(
                    "Coverage",
                    format!("{:.1}%", state.coverage.line_percent()),
                )),
        );

        div().flex().flex_col().gap(px(theme::SP3)).child(
            div()
                .flex()
                .flex_row()
                .gap(px(theme::SP3))
                .child(div().flex_1().child(design))
                .child(div().flex_1().child(simulation))
                .child(div().flex_1().child(health)),
        )
    }
}
