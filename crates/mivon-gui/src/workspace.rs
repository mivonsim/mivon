//! Workspace Shell — navigasi, layout, docking, dan session manager.
//!
//! Panel dapat dibuka, ditutup, di-resize, dan di-dock sesuai workspace.
//! Shared investigation context: active run, active time, selected instance,
//! selected signal di-kebab di seluruh panel.

use gpui::prelude::*;
use gpui::{Context, Window, div, px, rgb, IntoElement};

use super::app::MivonApp;
use super::state::{GuiState, MainTab};
use super::panels::{
    CoveragePanel, CausalGraphPanel, ClockResetPanel, CommandPalette,
    DebugInvestigationPanel, DesignExplorerPanel, DifferentialPanel, EventTracePanel,
    FailureInvestigationPanel, FsmPanel, InvestigationNotebook, OverviewPanel, ProfilerPanel,
    ReportsPanel, RegressionManagementPanel, SimulationPanel, SignalExplorerPanel,
    StatusbarPanel, TracePanel, TransactionAnalysisPanel, VerificationPanel, WaveformPanel,
};

/// Workspace shell — root layout yang menampung semua panel.
pub struct WorkspaceShell {
    active_panel: MainTab,
}

impl WorkspaceShell {
    pub fn new() -> Self {
        Self {
            active_panel: MainTab::Overview,
        }
    }

    pub fn set_active_panel(&mut self, tab: MainTab) {
        self.active_panel = tab;
    }

    pub fn render(
        &mut self,
        window: &mut Window,
        cx: &mut Context<MivonApp>,
        state: &mut GuiState,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(0x171717))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .child(self.render_nav(window, cx))
                    .child(self.render_content(window, cx, state)),
            )
    }

    fn render_nav(&mut self, _window: &mut Window, _cx: &mut Context<MivonApp>) -> impl IntoElement {
        let active = self.active_panel;
        div()
            .flex()
            .flex_col()
            .bg(rgb(0x262626))
            .child(nav_item("Overview", MainTab::Overview, active))
            .child(nav_item("Design Explorer", MainTab::DesignExplorer, active))
            .child(nav_item("Simulation", MainTab::Simulation, active))
            .child(nav_item("Waveform", MainTab::WaveformAnalysis, active))
            .child(nav_item("Debug & Inv.", MainTab::DebugInvestigation, active))
            .child(nav_item("Differential", MainTab::DifferentialAnalysis, active))
            .child(nav_item("Verification", MainTab::Verification, active))
            .child(nav_item("Coverage", MainTab::CoverageMetrics, active))
            .child(nav_item("Trace", MainTab::TraceData, active))
            .child(nav_item("Reports", MainTab::Reports, active))
            .child(nav_item("Notebook", MainTab::InvestigationNotebook, active))
            .child(nav_item("Signal Explorer", MainTab::SignalExplorer, active))
            .child(nav_item("Event Trace", MainTab::EventTrace, active))
            .child(nav_item("Causal Graph", MainTab::CausalGraph, active))
            .child(nav_item("Failure Inv.", MainTab::FailureInvestigation, active))
            .child(nav_item("Profiler", MainTab::ProfilerAnalysis, active))
            .child(nav_item("Transaction", MainTab::TransactionAnalysis, active))
            .child(nav_item("Clock & Reset", MainTab::ClockReset, active))
            .child(nav_item("FSM Explorer", MainTab::FsmAnalysis, active))
            .child(nav_item("Regression", MainTab::RegressionAnalysis, active))
    }

    fn render_content(
        &mut self,
        window: &mut Window,
        cx: &mut Context<MivonApp>,
        state: &mut GuiState,
    ) -> impl IntoElement {
        div()
            .flex()
            .flex_1()
            .size_full()
            .child(match self.active_panel {
                MainTab::Overview => div().child(OverviewPanel::render(state)),
                MainTab::DesignExplorer => {
                    div().child(DesignExplorerPanel::render(state))
                }
                MainTab::Simulation => div().child(SimulationPanel::render(window, cx, state)),
                MainTab::WaveformAnalysis => div().child(WaveformPanel::render(state)),
                MainTab::DebugInvestigation => {
                    div().child(DebugInvestigationPanel::render(state))
                }
                MainTab::DifferentialAnalysis => {
                    div().child(DifferentialPanel::render(state))
                }
                MainTab::Verification => div().child(VerificationPanel::render(state)),
                MainTab::CoverageMetrics => div().child(CoveragePanel::render(state)),
                MainTab::TraceData => div().child(TracePanel::render(state)),
                MainTab::Reports => div().child(ReportsPanel::render(state)),
                MainTab::InvestigationNotebook => {
                    div().child(InvestigationNotebook::render(state))
                }
                MainTab::SignalExplorer => {
                    div().child(SignalExplorerPanel::render(state))
                }
                MainTab::EventTrace => {
                    div().child(EventTracePanel::render(state))
                }
                MainTab::CausalGraph => {
                    div().child(CausalGraphPanel::render(state))
                }
                MainTab::FailureInvestigation => {
                    div().child(FailureInvestigationPanel::render(state))
                }
                MainTab::ProfilerAnalysis => {
                    div().child(ProfilerPanel::render(state))
                }
                MainTab::TransactionAnalysis => {
                    div().child(TransactionAnalysisPanel::render(state))
                }
                MainTab::ClockReset => {
                    div().child(ClockResetPanel::render(state))
                }
                MainTab::FsmAnalysis => {
                    div().child(FsmPanel::render(state))
                }
                MainTab::RegressionAnalysis => {
                    div().child(RegressionManagementPanel::render(state))
                }
            })
    }
}

/// Item navigasi dengan highlight saat aktif.
fn nav_item(label: &'static str, tab: MainTab, active: MainTab) -> impl IntoElement {
    let is_active = active == tab;
    div()
        .flex()
        .flex_row()
        .px(px(12.0))
        .py(px(8.0))
        .bg(if is_active { rgb(0x3a3a3a) } else { rgb(0x262626) })
        .text_color(if is_active { rgb(0x0ea5e9) } else { rgb(0xa0a0a0) })
        .child(label)
}
