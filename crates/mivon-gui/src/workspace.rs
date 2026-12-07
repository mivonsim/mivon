//! Workspace Shell — navigasi, layout, docking, dan session manager.
//!
//! Panel dapat dibuka, ditutup, di-resize, dan di-dock sesuai workspace.
//! Shared investigation context: active run, active time, selected instance,
//! selected signal di-kebab di seluruh panel.

use gpui::prelude::*;
use gpui::{Context, Window, div, px, rgb, IntoElement};

use super::app::MivonApp;
use super::state::{BottomTab, GuiState, MainTab};
use super::panels::{
    BenchmarkPanel, CausalGraphPanel, CiPanel, ClockResetPanel,
    CoveragePanel, DataTraceManagementPanel, DebugInvestigationPanel,
    DesignExplorerPanel, DifferentialPanel, EventTracePanel, EnterpriseCollabPanel,
    FailureInvestigationPanel, FormalPanel, FsmPanel, InvestigationNotebook,
    OverviewPanel, PipelinePanel, ProfilerPanel, ReportsPanel,
    RegressionManagementPanel, SimulationPanel, SignalExplorerPanel,
    SynthesisPanel, TracePanel, TransactionAnalysisPanel,
    ToolEnvironmentPanel, VerificationPanel, WaveformPanel, WorkspacePresetsPanel,
};

/// Workspace shell — root layout yang menampung semua panel.
#[allow(clippy::new_without_default)]
pub struct WorkspaceShell {
    active_panel: MainTab,
    bottom_tab: BottomTab,
}

#[allow(clippy::new_without_default)]
impl WorkspaceShell {
    pub fn new() -> Self {
        Self {
            active_panel: MainTab::Overview,
            bottom_tab: BottomTab::Console,
        }
    }

    pub fn set_active_panel(&mut self, tab: MainTab) {
        self.active_panel = tab;
    }

    pub fn set_bottom_tab(&mut self, tab: BottomTab) {
        self.bottom_tab = tab;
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
            .child(self.render_bottom(state))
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
            .child(nav_item("Tool & Env", MainTab::ToolEnvironment, active))
            .child(nav_item("Enterprise Collab", MainTab::EnterpriseCollab, active))
            .child(nav_item("Data & Trace", MainTab::DataTraceManagement, active))
            .child(nav_item("Workspace Presets", MainTab::WorkspacePresets, active))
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
                MainTab::ToolEnvironment => {
                    div().child(ToolEnvironmentPanel::render(state))
                }
                MainTab::EnterpriseCollab => {
                    div().child(EnterpriseCollabPanel::render(state))
                }
                MainTab::DataTraceManagement => {
                    div().child(DataTraceManagementPanel::render(state))
                }
                MainTab::WorkspacePresets => {
                    div().child(WorkspacePresetsPanel::render(state))
                }
            })
    }

    fn render_bottom(&self, state: &GuiState) -> impl IntoElement {
        let _ = state;

        div()
            .flex()
            .flex_col()
            .bg(rgb(0x262626))
            .text_color(rgb(0xe0e0e0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .px(px(8.0))
                    .py(px(4.0))
                    .bg(rgb(0x1a1a1a))
                    .child(nav_bottom_item("Problems", BottomTab::Problems, self.bottom_tab))
                    .child(nav_bottom_item("Console", BottomTab::Console, self.bottom_tab))
                    .child(nav_bottom_item("Signals", BottomTab::Signals, self.bottom_tab))
                    .child(nav_bottom_item("Waveform", BottomTab::Waveform, self.bottom_tab))
                    .child(nav_bottom_item("Trace", BottomTab::Trace, self.bottom_tab))
                    .child(nav_bottom_item("Benchmark", BottomTab::Benchmark, self.bottom_tab))
                    .child(nav_bottom_item("Coverage", BottomTab::Coverage, self.bottom_tab))
                    .child(nav_bottom_item("Assertions", BottomTab::Assertions, self.bottom_tab))
                    .child(nav_bottom_item("Terminal", BottomTab::Terminal, self.bottom_tab))
                    .child(nav_bottom_item("Pipeline", BottomTab::Pipeline, self.bottom_tab))
                    .child(nav_bottom_item("Debugger", BottomTab::Debugger, self.bottom_tab))
                    .child(nav_bottom_item("Regression", BottomTab::Regression, self.bottom_tab))
                    .child(nav_bottom_item("Synthesis", BottomTab::Synthesis, self.bottom_tab))
                    .child(nav_bottom_item("Formal", BottomTab::Formal, self.bottom_tab))
                    .child(nav_bottom_item("CI", BottomTab::Ci, self.bottom_tab))
            )
            .child(self.render_bottom_content(state))
    }

    fn render_bottom_content(&self, state: &GuiState) -> impl IntoElement {
        match self.bottom_tab {
            BottomTab::Problems => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child("Problems Panel")
                .child("Diagnostics will appear here"),
            BottomTab::Console => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child("Console")
                .child("Command output will appear here"),
            BottomTab::Signals => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child("Signals Panel")
                .child("Signal values will appear here"),
            BottomTab::Waveform => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child("Waveform Panel")
                .child("Waveform preview will appear here"),
            BottomTab::Trace => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child("Trace Panel")
                .child("Event trace will appear here"),
            BottomTab::Benchmark => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child(BenchmarkPanel::render(state)),
            BottomTab::Coverage => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child("Coverage Panel")
                .child("Detailed coverage will appear here"),
            BottomTab::Assertions => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child("Assertions Panel")
                .child("Assertion details will appear here"),
            BottomTab::Terminal => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child("Terminal Panel")
                .child("Terminal output will appear here"),
            BottomTab::Pipeline => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child(PipelinePanel::render(state)),
            BottomTab::Debugger => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child(DebugInvestigationPanel::render(state)),
            BottomTab::Regression => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child("Regression Panel")
                .child("Regression details will appear here"),
            BottomTab::Synthesis => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child(SynthesisPanel::render(state)),
            BottomTab::Formal => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child(FormalPanel::render(state)),
            BottomTab::Ci => div()
                .flex()
                .flex_col()
                .px(px(8.0))
                .py(px(4.0))
                .child(CiPanel::render(state)),
        }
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

/// Item navigasi bottom tab dengan highlight saat aktif.
fn nav_bottom_item(label: &'static str, tab: BottomTab, active: BottomTab) -> impl IntoElement {
    let is_active = active == tab;
    div()
        .flex()
        .flex_row()
        .items_center()
        .px(px(8.0))
        .py(px(4.0))
        .bg(if is_active { rgb(0x3a3a3a) } else { rgb(0x1a1a1a) })
        .text_color(if is_active { rgb(0x0ea5e9) } else { rgb(0xa0a0a0) })
        .child(label)
}
